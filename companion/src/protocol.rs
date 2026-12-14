//! Talking to the unit. DipStick's USB serial port takes a line and answers with that line, the
//! answer itself, and "ch> ". One command at a time.

use crate::rf::Point;
use std::io;
use std::time::{Duration, Instant};

pub const W: usize = 480;
pub const H: usize = 800;
const PROMPT: &[u8] = b"ch> ";

/// The wire: a serial port, the made-up unit, or a simulated board running real firmware.
pub trait Link {
    fn write_all(&mut self, data: &[u8]) -> io::Result<()>;
    /// Whatever has arrived, up to the buffer's size. `Ok(0)` when nothing came in a short while.
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize>;
    /// The screen's pixels, where they can be had without asking the firmware (a simulated board).
    fn frame(&mut self) -> Option<io::Result<Vec<u16>>> {
        None
    }
    /// Whether `frame` gives anything.
    fn live(&self) -> bool {
        false
    }
    /// Press a key on the board itself. `false` where that cannot be done: send the command.
    fn press(&mut self, _key: char, _long: bool) -> bool {
        false
    }
    /// Put a finger on the board's touch panel, or lift it. `false` as for `press`.
    fn finger(&mut self, _at: Option<(u16, u16)>) -> bool {
        false
    }
    /// Whether the firmware answers commands. A simulated board running a build with no USB port
    /// has a screen and keys and nothing else.
    fn commands(&self) -> bool {
        true
    }
}

pub struct SerialLink(Box<dyn serialport::SerialPort>);

impl SerialLink {
    pub fn open(path: &str) -> Result<Self, Error> {
        let mut port = serialport::new(path, 115_200)
            .timeout(Duration::from_millis(40))
            .open()
            .map_err(|e| Error::Io(io::Error::other(format!("{path}: {e}"))))?;
        let _ = port.write_data_terminal_ready(true);
        Ok(Self(port))
    }
}

impl Link for SerialLink {
    fn write_all(&mut self, data: &[u8]) -> io::Result<()> {
        io::Write::write_all(&mut self.0, data)?;
        io::Write::flush(&mut self.0)
    }
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match io::Read::read(&mut self.0, buf) {
            Ok(n) => Ok(n),
            Err(e) if matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => Ok(0),
            Err(e) => Err(e),
        }
    }
}

#[derive(Debug)]
pub enum Error {
    /// The port itself failed: the unit was unplugged or switched off.
    Io(io::Error),
    /// The unit stopped answering part way.
    Timeout(String),
    /// The unit answered something this program does not understand.
    Protocol(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(e) => write!(f, "{e}"),
            Error::Timeout(s) | Error::Protocol(s) => f.write_str(s),
        }
    }
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Error::Io(e)
    }
}

/// What `version` says.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info {
    pub firmware: String,
    pub synthesizers: String,
    pub screen_id: String,
}

impl Info {
    pub fn parse(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        let firmware = lines.next()?.trim().to_string();
        if !firmware.contains("DipStick") {
            return None;
        }
        let mut info = Info { firmware, ..Default::default() };
        for l in lines {
            if let Some(v) = l.strip_prefix("Synthesizers:") {
                info.synthesizers = v.trim().to_string();
            } else if let Some(v) = l.strip_prefix("Screen ID:") {
                info.screen_id = v.trim().to_string();
            }
        }
        Some(info)
    }
}

pub struct Device {
    link: Box<dyn Link>,
    buf: Vec<u8>,
}

/// How long the unit may say nothing before a command is given up on. A scan may wait three
/// seconds for the screen's own sweep before it starts.
const QUIET: Duration = Duration::from_secs(6);

impl Device {
    pub fn new(link: Box<dyn Link>) -> Self {
        Self { link, buf: Vec::new() }
    }

    /// Read once. `Ok(true)` if something came.
    fn fill(&mut self) -> Result<bool, Error> {
        let mut chunk = [0u8; 16384];
        let n = self.link.read(&mut chunk)?;
        self.buf.extend_from_slice(&chunk[..n]);
        Ok(n > 0)
    }

    /// Whether the screen comes straight from a simulated board, so it can be shown as it changes.
    pub fn live(&self) -> bool {
        self.link.live()
    }

    /// Whether the firmware answers commands at all.
    pub fn commands(&self) -> bool {
        self.link.commands()
    }

    /// Throw away whatever the unit is still sending, and leave it at its prompt.
    pub fn sync(&mut self) -> Result<(), Error> {
        if !self.link.commands() {
            return Ok(());
        }
        self.link.write_all(b"\r")?;
        let mut last = Instant::now();
        let start = last;
        while last.elapsed() < Duration::from_millis(250) && start.elapsed() < Duration::from_secs(4) {
            if self.fill()? {
                last = Instant::now();
            }
        }
        self.buf.clear();
        Ok(())
    }

    fn send(&mut self, line: &str) -> Result<(), Error> {
        if !self.link.commands() {
            return Err(Error::Protocol("This firmware has no USB port (that came with V0.7), so only its screen and keys work here.".into()));
        }
        self.link.write_all(format!("{line}\r").as_bytes())?;
        // the unit starts its answer by repeating the line
        let echo = format!("{line}\r\n").into_bytes();
        let mut last = Instant::now();
        loop {
            if let Some(i) = find(&self.buf, &echo) {
                self.buf.drain(..i + echo.len());
                return Ok(());
            }
            if self.fill()? {
                last = Instant::now();
            } else if last.elapsed() > QUIET {
                return Err(Error::Timeout(format!("The unit did not answer \"{line}\".")));
            }
        }
    }

    /// A command whose answer is text.
    pub fn text(&mut self, line: &str) -> Result<String, Error> {
        self.send(line)?;
        let mut last = Instant::now();
        loop {
            if self.buf.ends_with(PROMPT) {
                let n = self.buf.len() - PROMPT.len();
                let out = String::from_utf8_lossy(&self.buf[..n]).into_owned();
                self.buf.clear();
                return Ok(out);
            }
            if self.fill()? {
                last = Instant::now();
            } else if last.elapsed() > QUIET {
                return Err(Error::Timeout(format!("The unit's answer to \"{line}\" stopped part way.")));
            }
        }
    }

    pub fn version(&mut self) -> Result<Info, Error> {
        let text = self.text("version")?;
        Info::parse(&text).ok_or_else(|| Error::Protocol("Not a unit running DipStick.".into()))
    }

    /// The screen, as 480 x 800 pixels of red, green, blue, alpha.
    pub fn capture(&mut self) -> Result<Vec<u8>, Error> {
        if let Some(fb) = self.link.frame() {
            return Ok(fb?.into_iter().flat_map(rgb565).collect());
        }
        self.send("capture rle")?;
        let mut rgba = Vec::with_capacity(W * H * 4);
        let mut at = 0;
        let mut last = Instant::now();
        while rgba.len() < W * H * 4 {
            while at + 3 <= self.buf.len() && rgba.len() < W * H * 4 {
                let px = rgb565(u16::from_be_bytes([self.buf[at], self.buf[at + 1]]));
                for _ in 0..=self.buf[at + 2] {
                    rgba.extend_from_slice(&px);
                }
                at += 3;
            }
            if rgba.len() >= W * H * 4 {
                break;
            }
            if self.buf.ends_with(PROMPT) && find(&self.buf, b"Commands:").is_some() {
                self.buf.clear();
                return Err(Error::Protocol("This DipStick build cannot send its screen this way. It needs V0.7 test 2 or later.".into()));
            }
            if self.fill()? {
                last = Instant::now();
            } else if last.elapsed() > QUIET {
                self.buf.clear();
                return Err(Error::Timeout("The picture of the screen stopped part way.".into()));
            }
        }
        if rgba.len() != W * H * 4 {
            self.buf.clear();
            return Err(Error::Protocol("The picture of the screen is the wrong size.".into()));
        }
        self.buf.drain(..at);
        let mut last = Instant::now();
        while self.buf.len() < PROMPT.len() {
            if self.fill()? {
                last = Instant::now();
            } else if last.elapsed() > QUIET {
                return Err(Error::Timeout("The picture of the screen did not end.".into()));
            }
        }
        if self.buf != PROMPT {
            self.buf.clear();
            return Err(Error::Protocol("Unexpected data after the picture of the screen.".into()));
        }
        self.buf.clear();
        Ok(rgba)
    }

    /// `l`, `m` or `r`; `long` holds it 0.8 s.
    pub fn key(&mut self, key: char, long: bool) -> Result<(), Error> {
        if self.link.press(key, long) {
            return Ok(());
        }
        let line = if long { format!("key {key} long") } else { format!("key {key}") };
        self.expect_empty(&line)
    }

    pub fn touch(&mut self, x: u16, y: u16) -> Result<(), Error> {
        if self.link.finger(Some((x, y))) {
            return Ok(());
        }
        self.expect_empty(&format!("touch {x} {y}"))
    }

    pub fn release(&mut self) -> Result<(), Error> {
        if self.link.finger(None) {
            return Ok(());
        }
        self.expect_empty("release")
    }

    fn expect_empty(&mut self, line: &str) -> Result<(), Error> {
        let answer = self.text(line)?;
        if answer.trim().is_empty() {
            Ok(())
        } else if answer.starts_with("Commands:") {
            Err(Error::Protocol(format!("This DipStick build does not know \"{}\". It needs V0.7 test 2 or later.", line.split(' ').next().unwrap_or(line))))
        } else {
            Err(Error::Protocol(format!("The unit refused \"{line}\": {}", answer.trim())))
        }
    }

    /// Measure `n` points from `f0` to `f1` Hz now.
    pub fn scan(&mut self, f0: u64, f1: u64, n: u32) -> Result<Vec<Point>, Error> {
        let text = self.text(&format!("scan {f0} {f1} {n}"))?;
        let points = parse_points(&text)?;
        if points.len() != n as usize {
            return Err(Error::Protocol(match text.lines().next() {
                Some(l) if points.is_empty() => format!("The unit refused the scan: {l}"),
                _ => format!("The scan stopped after {} of {n} points.", points.len()),
            }));
        }
        Ok(points)
    }

    /// The sweep the unit's screen is running, with its last readings.
    pub fn screen_sweep(&mut self) -> Result<Vec<Point>, Error> {
        let sweep = self.text("sweep")?;
        let v: Vec<u64> = sweep.split_whitespace().filter_map(|s| s.parse().ok()).collect();
        let [f0, f1, n] = v[..] else {
            return Err(Error::Protocol(format!("Unexpected answer to \"sweep\": {}", sweep.trim())));
        };
        let data = self.text("data")?;
        let mut points = Vec::new();
        for (i, l) in data.lines().filter(|l| !l.trim().is_empty()).enumerate() {
            let mut it = l.split_whitespace().map(str::parse::<f64>);
            let (Some(Ok(re)), Some(Ok(im)), None) = (it.next(), it.next(), it.next()) else {
                return Err(Error::Protocol(format!("Unexpected line in the readings: {l}")));
            };
            let f = if n > 1 { f0 as f64 + (f1 - f0) as f64 * i as f64 / (n - 1) as f64 } else { f0 as f64 };
            points.push(Point { f, re, im });
        }
        if points.len() != n as usize {
            return Err(Error::Protocol(format!("The unit sent {} readings for a sweep of {n} points.", points.len())));
        }
        Ok(points)
    }

    /// "applied start stop points" or "none"
    pub fn calibration(&mut self) -> Result<String, Error> {
        Ok(self.text("cal")?.trim().to_string())
    }
}

fn parse_points(text: &str) -> Result<Vec<Point>, Error> {
    let mut points = Vec::new();
    for l in text.lines().filter(|l| !l.trim().is_empty()) {
        let mut it = l.split_whitespace().map(str::parse::<f64>);
        match (it.next(), it.next(), it.next(), it.next()) {
            (Some(Ok(f)), Some(Ok(re)), Some(Ok(im)), None) => points.push(Point { f, re, im }),
            _ if points.is_empty() => return Ok(points), // a refusal, in words
            _ => return Err(Error::Protocol(format!("Unexpected line in the scan: {l}"))),
        }
    }
    Ok(points)
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// 5 bits red, 6 green, 5 blue -> red, green, blue, alpha
pub fn rgb565(v: u16) -> [u8; 4] {
    let (r, g, b) = ((v >> 11) as u32, (v >> 5 & 63) as u32, (v & 31) as u32);
    [(r * 255 / 31) as u8, (g * 255 / 63) as u8, (b * 255 / 31) as u8, 255]
}

/// A readable form of the unit's calibration line.
pub fn describe_calibration(cal: &str) -> String {
    let v: Vec<&str> = cal.split_whitespace().collect();
    match v[..] {
        ["applied", f0, f1, n] => match (f0.parse::<f64>(), f1.parse::<f64>()) {
            (Ok(a), Ok(b)) => format!("Calibrated {} to {} MHz ({n} points)", trim_mhz(a), trim_mhz(b)),
            _ => "Calibrated".into(),
        },
        ["none"] => "Not calibrated: readings are raw".into(),
        _ => String::new(),
    }
}

fn trim_mhz(f: f64) -> String {
    let s = format!("{:.3}", f / 1e6);
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::SimUnit;

    fn unit() -> Device {
        Device::new(Box::new(SimUnit::new()))
    }

    #[test]
    fn version_names_the_firmware() {
        let mut d = unit();
        d.sync().unwrap();
        let info = d.version().unwrap();
        assert!(info.firmware.contains("DipStick"));
        assert_eq!(info.synthesizers, "MAX type");
        assert_eq!(info.screen_id, "00 80 00");
    }

    #[test]
    fn the_screen_arrives_whole_and_the_port_is_usable_after() {
        let mut d = unit();
        let a = d.capture().unwrap();
        assert_eq!(a.len(), W * H * 4);
        assert!(a.chunks(4).any(|p| p != [0, 0, 0, 255]), "an all-black picture");
        assert!(d.version().is_ok());
        d.key('l', false).unwrap();
        let b = d.capture().unwrap();
        assert_ne!(a, b, "a key changed nothing on the simulated screen");
    }

    #[test]
    fn touch_and_release() {
        let mut d = unit();
        let a = d.capture().unwrap();
        d.touch(240, 400).unwrap();
        d.release().unwrap();
        assert_ne!(a, d.capture().unwrap());
        assert!(matches!(d.touch(480, 0), Err(Error::Protocol(_))));
    }

    #[test]
    fn a_scan_has_the_points_asked_for() {
        let mut d = unit();
        let p = d.scan(140_000_000, 150_000_000, 51).unwrap();
        assert_eq!(p.len(), 51);
        assert_eq!(p[0].f, 140e6);
        assert_eq!(p[50].f, 150e6);
        let best = crate::rf::best(&p).unwrap();
        assert!((best.f - 145e6).abs() < 1e6 && best.swr() < 1.5, "dip at {} swr {}", best.f, best.swr());
        assert!(matches!(d.scan(10, 20, 5), Err(Error::Protocol(_))));
    }

    #[test]
    fn the_screens_own_sweep() {
        let mut d = unit();
        let p = d.screen_sweep().unwrap();
        assert_eq!(p.len(), 101);
        assert!(p[0].f < p[100].f);
        assert!(describe_calibration(&d.calibration().unwrap()).starts_with("Calibrated 0.05 to 1500 MHz"));
    }

    #[test]
    fn leftovers_from_an_earlier_program_are_skipped() {
        let mut sim = SimUnit::new();
        sim.inject(b"half a line of something\r\nch> ");
        let mut d = Device::new(Box::new(sim));
        assert!(d.version().is_ok());
    }

    #[test]
    fn an_older_build_is_named_as_such() {
        let mut d = Device::new(Box::new(SimUnit::old_firmware()));
        assert!(d.version().is_ok());
        let e = d.capture().unwrap_err().to_string();
        assert!(e.contains("V0.7 test 2"), "{e}");
        let e = d.key('m', false).unwrap_err().to_string();
        assert!(e.contains("V0.7 test 2"), "{e}");
        assert!(d.version().is_ok(), "the port is still in step afterwards");
    }

    #[test]
    fn colours() {
        assert_eq!(rgb565(0xFFFF), [255, 255, 255, 255]);
        assert_eq!(rgb565(0xF800), [255, 0, 0, 255]);
        assert_eq!(rgb565(0x07E0), [0, 255, 0, 255]);
        assert_eq!(rgb565(0x001F), [0, 0, 255, 255]);
    }
}
