//! Small log file (registro.log). It never writes file names or contents.

use std::io::Write;

pub fn write(line: &str) {
    let file = crate::settings::folder().join("registro.log");
    if std::fs::metadata(&file).is_ok_and(|m| m.len() > 512 * 1024) {
        let _ = std::fs::remove_file(&file);
    }
    let _ = std::fs::create_dir_all(crate::settings::folder());
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(file)
    {
        let _ = writeln!(f, "{line}");
    }
}

#[macro_export]
macro_rules! log {
    ($($t:tt)*) => { $crate::log::write(&format!($($t)*)) };
}
