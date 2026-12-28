//! What a command prints on stdout: results and JSON. Diagnostics go through `log` instead.

use std::fmt::Arguments;
use std::io::{self, Write};

/// Write a line to stdout. Exits when nobody can read it anymore, such as after `| head`.
pub fn write_line(line: Arguments<'_>) {
    let mut stdout = io::stdout().lock();
    if writeln!(stdout, "{line}").is_err() {
        std::process::exit(1);
    }
}

/// Print a line of command output on stdout.
macro_rules! out {
    () => { $crate::output::write_line(format_args!("")) };
    ($($arg:tt)*) => { $crate::output::write_line(format_args!($($arg)*)) };
}
pub(crate) use out;
