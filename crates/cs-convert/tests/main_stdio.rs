//! The binary must not hold a standard stream's lock for the whole run. `Stderr`'s lock is re-entrant
//! only on the thread that holds it, so while `main` held it, the studio's preview worker blocked forever on its first
//! diagnostic (`cs_pack`'s package compile writes to standard error), and character previews stayed on "Converting".
//! The window kept working, because the main thread owned the lock. Tests that call `cli::run` directly never take the
//! lock, so this checks `main` itself.

#[test]
fn main_passes_the_standard_streams_unlocked() {
    let main = include_str!("../src/main.rs");
    let code: String = main
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        !code.contains(".lock()"),
        "main.rs locks a standard stream; pass io::stdout() and io::stderr() unlocked"
    );
    assert!(code.contains("io::stderr()") && code.contains("io::stdout()"));
}
