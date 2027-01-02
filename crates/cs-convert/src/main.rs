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
    // CONV-088: a progress line on standard error at least every 30 s, for every command but the studio's window.
    let command = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .find(|arg| !arg.starts_with('-'))
        .unwrap_or_default();
    let _heartbeat = (command != "studio").then(|| {
        cs_convert::cli::progress::heartbeat(command, cs_convert::cli::progress::INTERVAL, io::stderr())
    });
    cs_convert::cli::run(&registry, std::env::args_os(), &mut stdout, &mut stderr).into()
}
