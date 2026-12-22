//! The three-pane merge window.

use std::{ops::Range, path::Path, process, rc::Rc};

use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Bounds, Context, Entity, Hsla, IntoElement, KeyBinding,
    Menu, MenuItem, ParentElement as _, QuitMode, Render, SharedString, Styled as _, Subscription,
    TitlebarOptions, Window, WindowBounds, WindowOptions, actions, canvas,
    component::{
        ActiveTheme as _, Theme, h_flex,
        input::{
            Editor, EditorState, LineDecoration, LineDecorationProvider, Spacer, SpacerProvider,
        },
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    px, size,
};

use crate::{
    EXIT_ERROR, EXIT_UNRESOLVED,
    alignment::{Padding, Pane, align},
    cli::MergePaths,
    merge::{Change, MergeModel},
    source::Sources,
};

actions!(merger, [Quit]);

/// There is one window, so closing it and quitting are the same.
#[cfg(target_os = "macos")]
const QUIT_KEYS: [&str; 2] = ["cmd-w", "cmd-q"];
#[cfg(not(target_os = "macos"))]
const QUIT_KEYS: [&str; 2] = ["ctrl-w", "ctrl-q"];

/// Open the merge window and run the event loop until it closes.
///
/// The process then exits with [`EXIT_UNRESOLVED`]. On macOS the event loop
/// ends the process itself, with 0, so the code is set as the app quits.
pub fn run(
    paths: MergePaths,
    sources: Sources,
    on_open: impl FnOnce(AnyWindowHandle, &mut App) + 'static,
) {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx| {
            gpui_kit::init(cx);
            cx.on_app_quit(|_| async { process::exit(EXIT_UNRESOLVED.into()) })
                .detach();
            cx.on_action(|_: &Quit, cx| cx.quit());
            cx.bind_keys(QUIT_KEYS.map(|keys| KeyBinding::new(keys, Quit, None)));
            cx.set_menus([Menu::new("merger").items([MenuItem::action("Quit merger", Quit)])]);

            let options = WindowOptions {
                titlebar: Some(TitlebarOptions {
                    title: Some(format!("{} — merger", paths.merged.display()).into()),
                    ..Default::default()
                }),
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(1500.), px(900.)),
                    cx,
                ))),
                ..Default::default()
            };
            let window = gpui_kit::open_window(options, cx, move |window, cx| {
                cx.new(|cx| MergeView::new(&paths, sources, window, cx))
            });
            cx.spawn(async move |cx| match window.await {
                Ok((window, _)) => cx.update(|cx| {
                    cx.activate(true);
                    on_open(window, cx);
                }),
                Err(error) => {
                    eprintln!("merger: cannot open a window: {error:#}");
                    process::exit(EXIT_ERROR.into());
                }
            })
            .detach();
        });
}

struct PaneView {
    pane: Pane,
    label: SharedString,
    editor: Entity<EditorState>,
    /// The scroll position that the other panes were last brought level with.
    synced_y: f64,
}

struct MergeView {
    panes: [PaneView; 3],
    summary: SharedString,
    _subscriptions: Vec<Subscription>,
}

impl MergeView {
    fn new(
        paths: &MergePaths,
        sources: Sources,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let model = MergeModel::new(sources.base.as_deref(), &sources.local, &sources.remote);
        let base = sources.base.as_deref();
        let texts = [&sources.local, base.unwrap_or(""), &sources.remote];
        let paddings = align(&model, texts);
        let language = language(&paths.merged);

        let mut paddings = paddings.into_iter();
        let panes = Pane::ALL.map(|pane| {
            let text = texts[pane as usize];
            let highlights = Rc::new(Highlights::new(
                &model,
                pane,
                paddings.next().unwrap_or_default(),
            ));
            let editor = cx.new(|cx| {
                let mut editor = EditorState::new(window, cx)
                    .language(language.clone())
                    // Rows are aligned one per line, and the panes must scroll
                    // over exactly the same height.
                    .soft_wrap(false)
                    .folding(false)
                    .scroll_beyond_last_line(Some(0))
                    .scroll_bounce(false)
                    // The editor would draw the `\r` of a CRLF; the header
                    // tells the line ending instead.
                    .default_value(text.replace("\r\n", "\n"));
                editor.set_readonly(true, cx);
                editor.create_line_decorations_collection(highlights.clone(), cx);
                editor.set_spacer_provider(Some(highlights), cx);
                editor
            });
            let title = match (pane, base) {
                (Pane::Local, _) => "LOCAL (yours)",
                (Pane::Base, Some(_)) => "RESULT (showing BASE)",
                (Pane::Base, None) => "RESULT (no common base)",
                (Pane::Remote, _) => "REMOTE (theirs)",
            };
            PaneView {
                pane,
                label: match line_ending(text) {
                    Some(ending) => format!("{title} · {ending}").into(),
                    None => title.into(),
                },
                editor,
                synced_y: 0.,
            }
        });

        let mut subscriptions: Vec<_> = panes
            .iter()
            .map(|PaneView { pane, editor, .. }| {
                let pane = *pane;
                cx.observe(editor, move |this, _, cx| this.sync_scroll(pane, cx))
            })
            .collect();
        subscriptions.push(cx.observe_window_appearance(window, |this, window, cx| {
            this.follow_appearance(window, cx);
        }));
        Theme::sync_system_appearance(Some(window), cx);
        panes[Pane::Base as usize]
            .editor
            .update(cx, |editor, cx| editor.focus(window, cx));

        Self {
            panes,
            summary: summary(&model),
            _subscriptions: subscriptions,
        }
    }

    /// Bring the other panes level with `source` if it has scrolled.
    ///
    /// Moving a pane notifies its observer in turn. By then `synced_y` holds
    /// the position it was moved to, so that call ends at the first check.
    fn sync_scroll(&mut self, source: Pane, cx: &mut Context<Self>) {
        let y = self.panes[source as usize].editor.read(cx).scroll_y_f64();
        if y == self.panes[source as usize].synced_y {
            return;
        }
        for pane in &mut self.panes {
            pane.synced_y = pane.editor.update(cx, |editor, cx| {
                if pane.pane != source {
                    editor.scroll_by_y_f64(y - editor.scroll_y_f64(), cx);
                }
                editor.scroll_y_f64()
            });
        }
    }

    /// An empty element that syncs the scrolling an editor does as it is laid
    /// out, such as to follow the caret: GPUI drops notifications while it
    /// draws, so the observers do not hear of it.
    fn sync_after_layout(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let view = cx.weak_entity();
        canvas(
            |_, _, _| {},
            move |_, _, _, cx| {
                cx.defer(move |cx| {
                    let _ = view.update(cx, |this, cx| {
                        for pane in Pane::ALL {
                            this.sync_scroll(pane, cx);
                        }
                    });
                });
            },
        )
        .size_0()
    }

    fn follow_appearance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        Theme::sync_system_appearance(Some(window), cx);
        // Spacers keep the color they were given.
        for pane in &self.panes {
            pane.editor
                .update(cx, |editor, cx| editor.refresh_spacers(cx));
        }
    }
}

impl Render for MergeView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let border = cx.theme().border;
        let panes = self.panes.iter().enumerate().map(|(index, pane)| {
            v_flex()
                .flex_1()
                .min_w_0()
                .h_full()
                .when(index > 0, |this| this.border_l_1().border_color(border))
                .child(
                    div()
                        .px_3()
                        .py_1()
                        .border_b_1()
                        .border_color(border)
                        .text_sm()
                        .truncate()
                        .child(pane.label.clone()),
                )
                .child(
                    div().flex_1().min_h_0().child(
                        Editor::new(&pane.editor)
                            .aria_label(pane.label.clone())
                            .readonly(true)
                            .appearance(false)
                            .h_full(),
                    ),
                )
        });
        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(
                div()
                    .px_3()
                    .py_1()
                    .border_b_1()
                    .border_color(border)
                    .text_sm()
                    .child(self.summary.clone()),
            )
            .child(h_flex().flex_1().min_h_0().items_stretch().children(panes))
            .child(self.sync_after_layout(cx))
    }
}

/// Colors the changed lines of one pane and pads it level with the others.
struct Highlights {
    lines: Vec<(Range<usize>, Change)>,
    paddings: Vec<(Padding, Option<Change>)>,
}

impl Highlights {
    fn new(model: &MergeModel, pane: Pane, paddings: Vec<Padding>) -> Self {
        let chunks = model.chunks();
        Self {
            lines: chunks
                .iter()
                .filter_map(|chunk| Some((chunk.range(pane), chunk.change_in(pane)?)))
                .collect(),
            paddings: paddings
                .into_iter()
                .map(|padding| {
                    let change = padding.chunk.and_then(|i| chunks[i].change_in(pane));
                    (padding, change)
                })
                .collect(),
        }
    }
}

impl LineDecorationProvider for Highlights {
    fn line_decorations(&self, rows: Range<usize>, cx: &App) -> Vec<LineDecoration> {
        let first = self.lines.partition_point(|(l, _)| l.end <= rows.start);
        self.lines[first..]
            .iter()
            .take_while(|(lines, _)| lines.start < rows.end)
            .flat_map(|(lines, change)| {
                let color = color(*change, cx).opacity(0.25);
                (lines.start.max(rows.start)..lines.end.min(rows.end))
                    .map(move |row| LineDecoration::new(row).with_background(color))
            })
            .collect()
    }
}

impl SpacerProvider for Highlights {
    fn spacers(&self, lines: Range<usize>, cx: &App) -> Vec<Spacer> {
        self.paddings
            .iter()
            .filter(|(padding, _)| lines.contains(&padding.line))
            .map(|(padding, change)| {
                let spacer = if padding.above {
                    Spacer::above(padding.line, padding.rows)
                } else {
                    Spacer::below(padding.line, padding.rows)
                };
                match change {
                    // Fainter than the lines, to tell blank rows from text.
                    Some(change) => spacer.with_background(color(*change, cx).opacity(0.1)),
                    None => spacer,
                }
            })
            .collect()
    }
}

fn color(change: Change, cx: &App) -> Hsla {
    let theme = cx.theme();
    match change {
        Change::Added => theme.green,
        Change::Deleted => theme.muted_foreground,
        Change::Modified => theme.blue,
        Change::Conflict => theme.red,
    }
}

fn summary(model: &MergeModel) -> SharedString {
    let count = |n: usize, noun: &str| match n {
        0 => format!("No {noun}s"),
        1 => format!("1 {noun}"),
        _ => format!("{n} {noun}s"),
    };
    format!(
        "{} · {}",
        count(model.change_count(), "change"),
        count(model.conflict_count(), "conflict")
    )
    .into()
}

/// Names the line ending unless it is plain LF.
fn line_ending(text: &str) -> Option<&'static str> {
    let (crlf, all) = (text.matches("\r\n").count(), text.matches('\n').count());
    match crlf {
        0 => None,
        _ if crlf == all => Some("CRLF"),
        _ => Some("mixed line endings"),
    }
}

/// The kit's name of the language that a file's extension stands for.
///
/// The kit knows the common extensions itself and shows unknown ones plain.
fn language(path: &Path) -> SharedString {
    let extension = path.extension().unwrap_or_default().to_string_lossy();
    match extension.to_lowercase().as_str() {
        "h" => "c".into(),
        "cc" | "cxx" | "hh" | "hpp" | "hxx" => "cpp".into(),
        "cjs" | "jsx" | "mjs" => "javascript".into(),
        "cts" | "mts" => "typescript".into(),
        "exs" => "elixir".into(),
        "gql" => "graphql".into(),
        "htm" => "html".into(),
        "mk" => "make".into(),
        "patch" => "diff".into(),
        "zsh" => "bash".into(),
        "" => "text".into(),
        other => other.to_owned().into(),
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{
        Modifiers, Pixels, ScrollDelta, ScrollEvent, TestAppContext, TouchPhase, VisualTestContext,
        WindowHandle, base::Root, component::highlighter::LanguageRegistry, point,
    };

    use super::*;

    fn open(
        cx: &mut TestAppContext,
        base: Option<&str>,
        local: &str,
        remote: &str,
    ) -> (Entity<MergeView>, VisualTestContext) {
        cx.update(gpui_kit::init);
        let sources = Sources {
            base: base.map(Into::into),
            local: local.into(),
            remote: remote.into(),
        };
        let paths = MergePaths {
            base: None,
            local: "l".into(),
            remote: "r".into(),
            merged: "m.rs".into(),
        };
        let mut view = None;
        let window: WindowHandle<Root> = cx.add_window(|window, cx| {
            let content = cx.new(|cx| MergeView::new(&paths, sources, window, cx));
            view = Some(content.clone());
            Root::new(content, window, cx)
        });
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        cx.simulate_resize(size(px(1200.), px(300.)));
        draw(&mut cx);
        (view.unwrap(), cx)
    }

    /// Two frames, so that what the first one notifies has been drawn.
    fn draw(cx: &mut VisualTestContext) {
        for _ in 0..2 {
            cx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });
            cx.run_until_parked();
        }
    }

    fn scroll_positions(view: &Entity<MergeView>, cx: &mut VisualTestContext) -> [f64; 3] {
        view.read_with(cx, |view, cx| {
            std::array::from_fn(|i| view.panes[i].editor.read(cx).scroll_y_f64())
        })
    }

    fn wheel(view: &Entity<MergeView>, pane: Pane, dy: Pixels, cx: &mut VisualTestContext) {
        let position = view.read_with(cx, |view, cx| {
            let editor = view.panes[pane as usize].editor.read(cx);
            editor.input_bounds().center()
        });
        cx.simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(0.), dy)),
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
            ..Default::default()
        });
        draw(cx);
    }

    /// 200 lines; LOCAL adds ten early on, REMOTE deletes some, one conflicts.
    fn long_texts() -> [String; 3] {
        let text = |edit: &dyn Fn(usize) -> Option<String>| -> String {
            (0..200).filter_map(edit).collect()
        };
        let local = text(&|i| match i {
            10 => Some("fn added() {}\n".repeat(10)),
            150 => Some("local\n".into()),
            _ => Some(format!("line {i}\n")),
        });
        let base = text(&|i| Some(format!("line {i}\n")));
        let remote = text(&|i| match i {
            40..45 => None,
            150 => Some("remote\nremote\n".into()),
            _ => Some(format!("line {i}\n")),
        });
        [local, base, remote]
    }

    #[gpui_kit::test]
    fn chunks_are_level_in_the_laid_out_editors(cx: &mut TestAppContext) {
        let [local, base, remote] = long_texts();
        for (base, local, remote) in [
            (Some(&*base), &*local, &*remote),
            (None, &*local, &*remote),
            (Some("a\nb\n"), "a\r\nb\r\nc\r\n", ""),
            (Some("a\nb"), "", "x\na\nb\n"),
        ] {
            let (view, cx) = open(cx, base, local, remote);
            let model = MergeModel::new(base, local, remote);
            view.read_with(&cx, |view, cx| {
                let maps = [0, 1, 2].map(|i| view.panes[i].editor.read(cx).display_map());
                let rows = maps.map(|map| map.display_row_count());
                assert_eq!(rows, [rows[0]; 3]);
                for chunk in model.chunks() {
                    // Where the first line of the chunk is, in panes that have one.
                    let tops: Vec<_> = Pane::ALL
                        .into_iter()
                        .filter(|pane| !chunk.range(*pane).is_empty())
                        .map(|pane| {
                            let line = chunk.range(pane).start;
                            maps[pane as usize].buffer_line_to_display_row(line)
                        })
                        .collect();
                    assert!(tops.iter().all(|top| *top == tops[0]), "{chunk:?} {tops:?}");
                }
            });
        }
    }

    #[gpui_kit::test]
    fn scrolling_any_pane_scrolls_all(cx: &mut TestAppContext) {
        let [local, base, remote] = long_texts();
        let (view, mut cx) = open(cx, Some(&base), &local, &remote);
        assert_eq!(scroll_positions(&view, &mut cx), [0.; 3]);

        wheel(&view, Pane::Local, px(-300.), &mut cx);
        assert_eq!(scroll_positions(&view, &mut cx), [-300.; 3]);
        wheel(&view, Pane::Remote, px(-500.), &mut cx);
        assert_eq!(scroll_positions(&view, &mut cx), [-800.; 3]);
        wheel(&view, Pane::Base, px(200.), &mut cx);
        assert_eq!(scroll_positions(&view, &mut cx), [-600.; 3]);

        // All panes stop at the same end.
        wheel(&view, Pane::Remote, px(-1_000_000.), &mut cx);
        let [end, ..] = scroll_positions(&view, &mut cx);
        assert!(end < -3000.);
        assert_eq!(scroll_positions(&view, &mut cx), [end; 3]);

        // Nothing drifts once the panes are at rest.
        draw(&mut cx);
        assert_eq!(scroll_positions(&view, &mut cx), [end; 3]);
    }

    #[gpui_kit::test]
    fn keyboard_navigation_scrolls_all_and_typing_changes_nothing(cx: &mut TestAppContext) {
        let [local, base, remote] = long_texts();
        let (view, mut cx) = open(cx, Some(&base), &local, &remote);
        cx.simulate_keystrokes("pagedown pagedown pagedown");
        draw(&mut cx);
        let [y, ..] = scroll_positions(&view, &mut cx);
        assert!(y < 0.);
        assert_eq!(scroll_positions(&view, &mut cx), [y; 3]);

        cx.simulate_input("typed");
        cx.simulate_keystrokes("backspace enter");
        view.read_with(&cx, |view, cx| {
            let values = [0, 1, 2].map(|i| view.panes[i].editor.read(cx).value());
            assert_eq!(values, [local, base, remote].map(SharedString::from));
        });
    }

    #[test]
    fn extensions_select_a_grammar() {
        for (file, expected) in [
            ("a.rs", "rust"),
            ("dir.d/a.HPP", "cpp"),
            ("a.py", "python"),
            ("a.jsx", "javascript"),
            ("a.tsx", "tsx"),
            ("a.yml", "yaml"),
        ] {
            let name = language(Path::new(file));
            let grammar = LanguageRegistry::singleton().language(&name);
            let found = grammar.map(|grammar| grammar.name.to_string());
            assert_eq!(found.as_deref(), Some(expected), "{file}");
        }
        assert_eq!(language(Path::new("LICENSE")), "text");
    }

    #[test]
    fn line_endings_are_named_unless_lf() {
        assert_eq!(line_ending("a\nb"), None);
        assert_eq!(line_ending("a\r\nb"), Some("CRLF"));
        assert_eq!(line_ending("a\r\nb\n"), Some("mixed line endings"));
    }
}
