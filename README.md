# merger

A desktop three-way merge tool, built with [gpui-kit](https://gpui-kit.com).
macOS comes first; Windows and Linux are targets too.

**Step 1 is view-only.** The window shows LOCAL on the left, the future result
(for now BASE) in the center and REMOTE on the right. Nothing can be resolved
yet, so merger never writes MERGED and always exits nonzero.

## Usage

```
merger <BASE> <LOCAL> <REMOTE> <MERGED>
merger [--base <BASE>] --local <LOCAL> --remote <REMOTE> --output <MERGED>
```

The names are those of `git mergetool`. The two forms cannot be mixed. A missing
or empty BASE means that there is no common base: the merge is then two-way, and
every difference is a conflict. Inputs must be UTF-8 text.

| Exit code | Meaning |
| --- | --- |
| 1 | The window was closed; the merge is unresolved |
| 2 | Bad arguments, unreadable or binary input, or no window |

## Git

Not useful for resolving conflicts until step 2:

```ini
[merge]
    tool = merger
[mergetool "merger"]
    cmd = merger --base \"$BASE\" --local \"$LOCAL\" --remote \"$REMOTE\" --output \"$MERGED\"
    trustExitCode = true
```

## Development

Needs the latest stable Rust, which gpui tracks. On macOS the Command Line Tools
are enough. `cargo test` briefly opens a real window, so it needs a desktop
session.
