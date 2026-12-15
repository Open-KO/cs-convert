use std::{
    io::{self, Write},
    process::ExitCode,
};

fn main() -> ExitCode {
    // The standard streams are passed unlocked: each write takes the lock for that write only. Holding either lock
    // for the whole run would block every other thread that writes to it (the studio's preview worker, whose package
    // compile prints diagnostics to standard error) for as long as the window is open.
    let mut stdout = io::stdout();
    let mut stderr = io::stderr();
    let registry = match cs_convert::stock_registry() {
        Ok(registry) => registry,
        Err(error) => {
            let _ = writeln!(stderr, "cs-convert: {error}");
            return ExitCode::FAILURE;
        }
    };
    cs_convert::cli::run(&registry, std::env::args_os(), &mut stdout, &mut stderr).into()
}
