//! Tracing to a rotating file, plus the console during development.
//!
//! The on-disk log is the diagnostic trail for failures the user only notices
//! after the fact ("it stopped working at some point this evening"). There is
//! no in-app journal: the settings panel links to this file instead.

use std::io::{self, Write};
use std::path::Path;

use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::fmt::time::ChronoLocal;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::EnvFilter;

/// Daily files kept on disk. Without a cap the folder grows forever, and a user
/// sending a log for a bug picks one file out of dozens, often an old one.
const KEPT_FILES: usize = 7;

/// Which build is running, and on what. Starts every log file, so a file from
/// the third day of an uptime still says which version wrote it.
fn banner() -> String {
    format!(
        "Zaapy {} on {} {}",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
    )
}

/// Initialise tracing. The returned guard flushes the file on drop and must be
/// kept alive for the lifetime of the process.
pub fn init(directory: &Path) -> Option<tracing_appender::non_blocking::WorkerGuard> {
    let filter = EnvFilter::try_from_env("ZAAPY_LOG").unwrap_or_else(|_| EnvFilter::new("info"));
    // Local time with its offset: the user reports "around ten tonight", and a
    // bare UTC timestamp is an hour or two off without saying so.
    let timer = ChronoLocal::rfc_3339();

    // Same prefix as the files written before the cap, so those are recognised
    // and pruned along with the new ones.
    let appender = std::fs::create_dir_all(directory).ok().and_then(|()| {
        RollingFileAppender::builder()
            .rotation(Rotation::DAILY)
            .filename_prefix("zaapy.log")
            .max_log_files(KEPT_FILES)
            .build(directory)
            .ok()
    });

    match appender.map(|appender| tracing_appender::non_blocking(Headed::new(appender))) {
        Some((writer, guard)) => {
            tracing_subscriber::registry()
                .with(filter)
                .with(
                    tracing_subscriber::fmt::layer()
                        .with_timer(timer.clone())
                        .with_ansi(false)
                        .with_writer(writer),
                )
                .with(
                    tracing_subscriber::fmt::layer()
                        .with_timer(timer)
                        .with_writer(std::io::stderr),
                )
                .init();
            Some(guard)
        }
        None => {
            tracing_subscriber::registry()
                .with(filter)
                .with(
                    tracing_subscriber::fmt::layer()
                        .with_timer(timer)
                        .with_writer(std::io::stderr),
                )
                .init();
            tracing::warn!(?directory, "no log directory; logging to stderr only");
            None
        }
    }
}

/// Writes [`banner`] ahead of the first event of each day. The appender rolls
/// over at UTC midnight, so the day is counted the same way: the banner lands
/// at the top of every file, the first one included.
struct Headed {
    inner: RollingFileAppender,
    day: Option<chrono::NaiveDate>,
}

impl Headed {
    fn new(inner: RollingFileAppender) -> Self {
        Self { inner, day: None }
    }
}

impl Write for Headed {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let today = chrono::Utc::now().date_naive();
        if self.day != Some(today) {
            self.day = Some(today);
            let now = chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Micros, false);
            writeln!(self.inner, "{now} ---- {} ----", banner())?;
        }
        self.inner.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}
