use std::process::ExitCode;

fn main() -> ExitCode {
    merger::run(std::env::args_os(), |_, _| {})
}
