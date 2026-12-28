// SPDX-License-Identifier: GPL-2.0-or-later
//! Records the diagnostic log of the Exynos modem and prints it as text.
//!
//! The modem only sends the log while this runs, so it costs nothing otherwise.
//! The recording can contain phone numbers, SIM card data and positions.

mod sdm;
mod state;
mod text;

use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::sleep;
use std::time::{Duration, Instant};

const PORT: &str = "/dev/wwan0dm0";
/// Below the firmware directory of the modem
const IMAGE: &str = "modem/images/default/modem.bin";
const REOPEN: Duration = Duration::from_secs(1);
const REQUEST_PERIOD: Duration = Duration::from_secs(5);

const HELP: &str = "\
Usage: modem-log [options]

Records the diagnostic log of the modem until it is stopped. Files are only
added to.

  -d, --device PATH    log port (default /dev/wwan0dm0)
  -i, --input FILE     decode a recording instead of the live log
  -o, --output FILE    write the text to a file and not to the terminal
  -r, --record FILE    write the raw log, and no text
  -s, --size MIB       start a new file at this size, and keep one old file
  -f, --firmware FILE  modem.bin of the running modem, for the text
  -h, --help           show this help

The log can contain phone numbers, SIM card data and positions.
";

static STOP: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_: libc::c_int) {
    STOP.store(true, Ordering::Relaxed);
}

struct Args {
    device: PathBuf,
    input: Option<PathBuf>,
    output: Option<PathBuf>,
    record: Option<PathBuf>,
    size: Option<u64>,
    firmware: PathBuf,
}

fn parse_args() -> Result<Option<Args>, lexopt::Error> {
    use lexopt::prelude::*;

    let mut args = Args {
        device: PORT.into(),
        input: None,
        output: None,
        record: None,
        size: None,
        firmware: modem_firmware::dir().join(IMAGE),
    };
    let mut parser = lexopt::Parser::from_env();
    while let Some(arg) = parser.next()? {
        match arg {
            Short('d') | Long("device") => args.device = parser.value()?.into(),
            Short('i') | Long("input") => args.input = Some(parser.value()?.into()),
            Short('o') | Long("output") => args.output = Some(parser.value()?.into()),
            Short('r') | Long("record") => args.record = Some(parser.value()?.into()),
            Short('s') | Long("size") => {
                args.size = Some(parser.value()?.parse::<u32>()?.max(1) as u64 * 1024 * 1024)
            }
            Short('f') | Long("firmware") => args.firmware = parser.value()?.into(),
            Short('h') | Long("help") => return Ok(None),
            _ => return Err(arg.unexpected()),
        }
    }
    Ok(Some(args))
}

/// Only root can read the files, as they have private data.
fn create(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .append(true)
        .create(true)
        .mode(0o600)
        .open(path)
}

/// A file that only grows. At a limit it becomes `.old` and a new one starts.
struct Rotating {
    path: PathBuf,
    file: File,
    max: Option<u64>,
}

impl Rotating {
    fn new(path: PathBuf, max: Option<u64>) -> Result<Self, String> {
        let file = create(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Self { path, file, max })
    }

    fn put(&mut self, data: &[u8]) -> io::Result<()> {
        // Somebody can have emptied the file.
        let len = self.file.metadata()?.len();
        if self
            .max
            .is_some_and(|m| len > 0 && len + data.len() as u64 > m)
        {
            let mut old = self.path.clone().into_os_string();
            old.push(".old");
            fs::rename(&self.path, old)?;
            self.file = create(&self.path)?;
        }
        self.file.write_all(data)
    }
}

struct Decoder {
    fw: text::Firmware,
    reader: sdm::Reader,
    state: state::State,
}

struct Sink {
    /// Without this the log is written as it is.
    decoder: Option<Decoder>,
    /// Without this it goes to the standard output.
    file: Option<Rotating>,
}

/// The local time, as the modem only counts from its own start.
fn now() -> String {
    // SAFETY: both calls only write to the structure, and zero is valid for it.
    let t = unsafe {
        let mut t: libc::tm = std::mem::zeroed();
        let s = libc::time(std::ptr::null_mut());
        libc::localtime_r(&s, &mut t);
        t
    };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        t.tm_year + 1900,
        t.tm_mon + 1,
        t.tm_mday,
        t.tm_hour,
        t.tm_min,
        t.tm_sec
    )
}

impl Sink {
    /// Marks in the text why the time of the modem jumps, or nothing follows.
    fn note(&mut self, what: &str) -> io::Result<()> {
        eprintln!("modem-log: {what}");
        match &mut self.file {
            Some(f) if self.decoder.is_some() => {
                f.put(format!("--- {} {what}\n", now()).as_bytes())
            }
            _ => Ok(()),
        }
    }

    fn put(&mut self, data: &[u8]) -> io::Result<()> {
        let mut text = Vec::new();
        let data = match &mut self.decoder {
            Some(d) => {
                d.reader.push(data);
                while let Some(p) = d.reader.next_packet() {
                    if let Some(c) = d.state.update(&p) {
                        let (s, ms) = (c.time_ms / 1000, c.time_ms % 1000);
                        writeln!(text, "{s:6}.{ms:03}  {:<34} {}", c.source, c.values)?;
                    }
                    for l in sdm::trace(&p).map_or_else(Vec::new, |r| d.fw.lines(r)) {
                        let (s, ms) = (l.time_ms / 1000, l.time_ms % 1000);
                        writeln!(text, "{s:6}.{ms:03}  {:<34} {}", l.source, l.text)?;
                    }
                }
                &text
            }
            None => data,
        };
        match &mut self.file {
            Some(f) => f.put(data),
            None => {
                let mut out = io::stdout().lock();
                out.write_all(data)?;
                out.flush()
            }
        }
    }
}

/// Reads until the port goes away, which it does when the modem restarts.
fn follow(device: &Path, sink: &mut Sink) -> io::Result<()> {
    use std::os::fd::AsRawFd;

    let mut port = OpenOptions::new().read(true).write(true).open(device)?;
    for c in sdm::start() {
        port.write_all(&c)?;
    }
    sink.note("log started")?;

    let mut buf = vec![0; 64 * 1024];
    let opened = Instant::now();
    let mut silent = true;
    let mut requested: Option<Instant> = None;
    while !STOP.load(Ordering::Relaxed) {
        if requested.is_none_or(|t| t.elapsed() >= REQUEST_PERIOD) {
            for c in sdm::request_text() {
                port.write_all(&c)?;
            }
            requested = Some(Instant::now());
        }
        let mut fd = libc::pollfd {
            fd: port.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one valid entry that lives for the whole call.
        if unsafe { libc::poll(&mut fd, 1, 200) } <= 0 {
            if silent && opened.elapsed() > Duration::from_secs(5) {
                sink.note("the modem does not send anything")?;
                silent = false;
            }
            continue;
        }
        match port.read(&mut buf) {
            Ok(0) => return Err(ErrorKind::UnexpectedEof.into()),
            Ok(n) => sink.put(&buf[..n])?,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
        silent = false;
    }

    // The command to stop would silence the modem until it boots again.
    Ok(())
}

fn run(args: Args) -> Result<(), String> {
    let decoder = match args.record {
        Some(_) => None,
        None => {
            let image = fs::read(&args.firmware)
                .map_err(|e| format!("{}: {e}", args.firmware.display()))?;
            Some(Decoder {
                fw: text::Firmware::new(&image)?,
                reader: sdm::Reader::default(),
                state: state::State::default(),
            })
        }
    };
    let file = args.record.or(args.output);
    let file = file.map(|p| Rotating::new(p, args.size)).transpose()?;
    let mut sink = Sink { decoder, file };

    if let Some(path) = args.input {
        let data = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        return match sink.put(&data) {
            Err(e) if e.kind() != ErrorKind::BrokenPipe => Err(e.to_string()),
            _ => Ok(()),
        };
    }

    // SAFETY: the handler only sets an atomic flag.
    unsafe {
        libc::signal(libc::SIGINT, on_signal as *const () as libc::sighandler_t);
        libc::signal(libc::SIGTERM, on_signal as *const () as libc::sighandler_t);
    }
    let mut waiting = false;
    while !STOP.load(Ordering::Relaxed) {
        let started = Instant::now();
        let ret = follow(&args.device, &mut sink);
        waiting &= started.elapsed() < REOPEN;
        match ret {
            Ok(()) => break,
            Err(e) if e.kind() == ErrorKind::BrokenPipe => break,
            Err(e) if e.kind() == ErrorKind::PermissionDenied => return Err(e.to_string()),
            Err(e) => {
                if !waiting {
                    let what = format!("waiting for the modem: {e}");
                    sink.note(&what).map_err(|e| e.to_string())?;
                }
                waiting = true;
                sleep(REOPEN);
                continue;
            }
        }
    }
    Ok(())
}

fn main() {
    let args = match parse_args() {
        Ok(Some(args)) => args,
        Ok(None) => return print!("{HELP}"),
        Err(e) => {
            eprintln!("modem-log: {e}");
            std::process::exit(2);
        }
    };
    if let Err(e) = run(args) {
        eprintln!("modem-log: {e}");
        std::process::exit(1);
    }
}
