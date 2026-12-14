//! The thread that owns the port. The window sends it requests and gets events back, so a slow
//! unit never freezes the window.

use crate::emu::{self, Emu, Setup};
use crate::protocol::{Device, Error, Info, SerialLink};
use crate::rf::Point;
use crate::sim::SimUnit;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// The first port that answers as DipStick.
    Auto,
    Port(String),
    /// The made-up unit, with an example antenna on it.
    Demo,
    /// A simulated board running real firmware.
    Board(Firmware, Setup),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Firmware {
    BuiltIn,
    File(PathBuf),
}

impl Firmware {
    pub fn name(&self) -> String {
        match self {
            Firmware::BuiltIn => emu::BUILT_IN_NAME.into(),
            Firmware::File(p) => p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned()),
        }
    }
}

fn switch_on(firmware: &Firmware, setup: &Setup) -> Result<(Device, String, Info), String> {
    let name = firmware.name();
    let emu = match firmware {
        Firmware::BuiltIn => Emu::new(emu::BUILT_IN, &name, setup)?,
        Firmware::File(p) => {
            let size = std::fs::metadata(p).map_err(|e| format!("{name}: {e}"))?.len();
            if size > 0x10_0000 {
                return Err(format!("{name} is too large to be a firmware file."));
            }
            Emu::new(&std::fs::read(p).map_err(|e| format!("{name}: {e}"))?, &name, setup)?
        }
    };
    let mut dev = Device::new(Box::new(emu));
    let info = if dev.commands() {
        dev.version().map_err(|e| format!("{name}: {e}"))?
    } else {
        Info { firmware: name, synthesizers: if setup.lmx { "LMX type" } else { "MAX type" }.into(), screen_id: String::new() }
    };
    Ok((dev, "simulated board".into(), info))
}

#[derive(Debug)]
pub enum Req {
    ListPorts,
    Connect(Target),
    Disconnect,
    Key(char, bool),
    Touch(u16, u16),
    Release,
    Capture,
    /// Refresh the picture this often, or only when asked.
    Auto(Option<Duration>),
    Scan { f0: u64, f1: u64, n: u32 },
    ScreenSweep,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Source {
    Scan,
    Screen,
}

pub enum Event {
    Ports(Vec<String>),
    Connected { port: String, info: Info },
    Disconnected(Option<String>),
    Screen { rgba: Vec<u8>, took: Duration },
    Sweep { points: Vec<Point>, source: Source, calibration: String, took: Duration },
    /// Something asked for did not happen; the port is still open.
    Failed(String),
}

/// Ports worth trying, likeliest first.
pub fn candidate_ports() -> Vec<String> {
    let Ok(ports) = serialport::available_ports() else { return Vec::new() };
    let mut ours = Vec::new();
    let mut maybe = Vec::new();
    for p in ports {
        let name = p.port_name;
        if name.contains("/dev/tty.") {
            continue; // macOS lists each port twice; the cu. one is the one to open
        }
        match p.port_type {
            serialport::SerialPortType::UsbPort(u) if u.vid == 0x0483 && u.pid == 0x5740 => ours.push(name),
            serialport::SerialPortType::UsbPort(_) => maybe.push(name),
            serialport::SerialPortType::Unknown if name.contains("ttyACM") || name.contains("usbmodem") => ours.push(name),
            _ => {}
        }
    }
    ours.sort();
    maybe.sort();
    ours.extend(maybe);
    ours
}

fn open(port: &str) -> Result<(Device, Info), Error> {
    let mut dev = Device::new(Box::new(SerialLink::open(port)?));
    dev.sync()?;
    let info = dev.version()?;
    Ok((dev, info))
}

fn connect(target: &Target) -> Result<(Device, String, Info), String> {
    match target {
        Target::Demo => {
            let mut dev = Device::new(Box::new(SimUnit::new()));
            let info = dev.version().map_err(|e| e.to_string())?;
            Ok((dev, "simulated unit".into(), info))
        }
        Target::Board(firmware, setup) => switch_on(firmware, setup),
        Target::Port(p) => open(p).map(|(d, i)| (d, p.clone(), i)).map_err(|e| e.to_string()),
        Target::Auto => {
            let ports = candidate_ports();
            if ports.is_empty() {
                return Err("No USB serial port found. Is the unit on, running DipStick, and connected with a data cable?".into());
            }
            let mut why = Vec::new();
            for p in &ports {
                match open(p) {
                    Ok((d, i)) => return Ok((d, p.clone(), i)),
                    Err(e) => why.push(format!("{p}: {e}")),
                }
            }
            Err(format!("No port answered as DipStick. {}", why.join("; ")))
        }
    }
}

pub fn run(rx: Receiver<Req>, tx: Sender<Event>, wake: impl Fn()) {
    let send = |e: Event| {
        let _ = tx.send(e);
        wake();
    };
    let mut dev: Option<Device> = None;
    let mut auto: Option<Duration> = None;
    let mut due: Option<Instant> = None; // when the next picture is wanted
    let mut again: Option<Instant> = None; // a second look after a key or a tap, for screens that take a moment
    let mut queue: VecDeque<Req> = VecDeque::new();
    let mut shown: Vec<u8> = Vec::new(); // a simulated board's screen is sent on only when it changes
    loop {
        if queue.is_empty() {
            let next = [due, again].into_iter().flatten().min();
            let wait = match (dev.is_some(), next) {
                (true, _) if dev.as_ref().is_some_and(Device::live) => Duration::from_millis(8),
                (true, Some(t)) => t.saturating_duration_since(Instant::now()),
                _ => Duration::from_millis(500),
            };
            match rx.recv_timeout(wait) {
                Ok(r) => queue.push_back(r),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
        queue.extend(rx.try_iter());
        // a finger dragged across the picture: only where it is now matters
        while matches!((queue.front(), queue.get(1)), (Some(Req::Touch(..)), Some(Req::Touch(..)))) {
            queue.pop_front();
        }
        let req = queue.pop_front();
        let mut result: Result<(), Error> = Ok(());
        match req {
            Some(Req::ListPorts) => send(Event::Ports(candidate_ports())),
            Some(Req::Connect(target)) => {
                dev = None;
                shown.clear();
                match connect(&target) {
                    Ok((d, port, info)) => {
                        dev = Some(d);
                        due = Some(Instant::now());
                        send(Event::Connected { port, info });
                    }
                    Err(e) => send(Event::Disconnected(Some(e))),
                }
            }
            Some(Req::Disconnect) => {
                dev = None;
                queue.clear();
                send(Event::Disconnected(None));
            }
            Some(Req::Auto(a)) => {
                auto = a;
                due = a.map(|_| Instant::now());
            }
            Some(req) => {
                if let Some(d) = dev.as_mut() {
                    let pressed = matches!(req, Req::Key(..) | Req::Touch(..) | Req::Release);
                    result = match req {
                        Req::Key(k, long) => d.key(k, long),
                        Req::Touch(x, y) => d.touch(x, y),
                        Req::Release => d.release(),
                        Req::Capture => {
                            due = Some(Instant::now());
                            Ok(())
                        }
                        Req::Scan { f0, f1, n } => {
                            let t = Instant::now();
                            d.scan(f0, f1, n).map(|points| {
                                let took = t.elapsed();
                                let calibration = d.calibration().unwrap_or_default();
                                send(Event::Sweep { points, source: Source::Scan, calibration, took });
                                ()
                            })
                        }
                        Req::ScreenSweep => {
                            let t = Instant::now();
                            d.screen_sweep().map(|points| {
                                let took = t.elapsed();
                                let calibration = d.calibration().unwrap_or_default();
                                send(Event::Sweep { points, source: Source::Screen, calibration, took });
                                ()
                            })
                        }
                        _ => Ok(()),
                    };
                    if pressed && result.is_ok() {
                        due = Some(Instant::now() + Duration::from_millis(120));
                        again = Some(Instant::now() + Duration::from_millis(900));
                    }
                }
            }
            None => {}
        }
        // the picture, when it is time and nothing else is waiting
        if result.is_ok() && queue.is_empty() {
            let now = Instant::now();
            let live = dev.as_ref().is_some_and(Device::live);
            let want = live || due.is_some_and(|t| t <= now) || again.is_some_and(|t| t <= now);
            if let (true, Some(d)) = (want, dev.as_mut()) {
                if again.is_some_and(|t| t <= now) {
                    again = None;
                }
                let t = Instant::now();
                result = d.capture().map(|rgba| {
                    if live && rgba == shown {
                        return;
                    }
                    if live {
                        shown.clone_from(&rgba);
                    }
                    send(Event::Screen { rgba, took: t.elapsed() })
                });
                due = auto.map(|a| Instant::now() + a);
            }
        }
        match result {
            Ok(()) => {}
            Err(Error::Io(e)) => {
                dev = None;
                queue.clear();
                send(Event::Disconnected(Some(format!("The connection to the unit was lost ({e})."))));
            }
            Err(e) => {
                // get back in step with the unit; if that fails too, the port is gone
                let recovered = dev.as_mut().is_some_and(|d| d.sync().is_ok());
                if recovered {
                    send(Event::Failed(e.to_string()));
                } else {
                    dev = None;
                    queue.clear();
                    send(Event::Disconnected(Some(e.to_string())));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    fn start() -> (Sender<Req>, Receiver<Event>) {
        let (tx, rx) = channel();
        let (etx, erx) = channel();
        std::thread::spawn(move || run(rx, etx, || {}));
        (tx, erx)
    }

    fn next(rx: &Receiver<Event>) -> Event {
        rx.recv_timeout(Duration::from_secs(10)).expect("the worker went quiet")
    }

    #[test]
    fn connect_shows_the_screen_and_a_key_refreshes_it() {
        let (tx, rx) = start();
        tx.send(Req::Connect(Target::Demo)).unwrap();
        assert!(matches!(next(&rx), Event::Connected { .. }));
        let Event::Screen { rgba: first, .. } = next(&rx) else { panic!("no picture after connecting") };
        tx.send(Req::Key('l', false)).unwrap();
        let Event::Screen { rgba: second, .. } = next(&rx) else { panic!("no picture after a key") };
        assert_ne!(first, second);
        // and the second look a little later
        assert!(matches!(next(&rx), Event::Screen { .. }));
    }

    #[test]
    fn a_scan_comes_back_with_the_calibration() {
        let (tx, rx) = start();
        tx.send(Req::Connect(Target::Demo)).unwrap();
        tx.send(Req::Scan { f0: 140_000_000, f1: 150_000_000, n: 21 }).unwrap();
        loop {
            match next(&rx) {
                Event::Sweep { points, source, calibration, .. } => {
                    assert_eq!((points.len(), source), (21, Source::Scan));
                    assert!(calibration.starts_with("applied"));
                    break;
                }
                Event::Failed(e) | Event::Disconnected(Some(e)) => panic!("{e}"),
                _ => {}
            }
        }
    }

    #[test]
    fn a_refused_scan_is_reported_and_the_port_stays_open() {
        let (tx, rx) = start();
        tx.send(Req::Connect(Target::Demo)).unwrap();
        tx.send(Req::Scan { f0: 10, f1: 20, n: 5 }).unwrap();
        loop {
            match next(&rx) {
                Event::Failed(e) => {
                    assert!(e.contains("refused"), "{e}");
                    break;
                }
                Event::Disconnected(e) => panic!("disconnected: {e:?}"),
                _ => {}
            }
        }
        tx.send(Req::ScreenSweep).unwrap();
        loop {
            if let Event::Sweep { source, .. } = next(&rx) {
                assert_eq!(source, Source::Screen);
                break;
            }
        }
    }

    #[test]
    fn a_simulated_board_shows_its_screen_by_itself() {
        let (tx, rx) = start();
        tx.send(Req::Connect(Target::Board(Firmware::BuiltIn, Setup { lmx: false, held: emu::KEY_LEFT }))).unwrap();
        let Event::Connected { info, .. } = next(&rx) else { panic!("the board did not start") };
        assert!(info.firmware.contains("V0.7.1"), "{info:?}");
        for _ in 0..3 {
            assert!(matches!(next(&rx), Event::Screen { .. }));
        }
        tx.send(Req::Connect(Target::Board(Firmware::File("no such file.bin".into()), Setup::default()))).unwrap();
        loop {
            if let Event::Disconnected(Some(why)) = next(&rx) {
                assert!(why.contains("no such file.bin"), "{why}");
                break;
            }
        }
    }

    #[test]
    fn a_drag_keeps_only_the_latest_position() {
        let (tx, rx) = start();
        tx.send(Req::Connect(Target::Demo)).unwrap();
        for i in 0..200 {
            tx.send(Req::Touch(100 + i, 300)).unwrap();
        }
        tx.send(Req::Release).unwrap();
        let t = Instant::now();
        loop {
            match next(&rx) {
                Event::Screen { .. } if t.elapsed() > Duration::from_millis(50) => break,
                Event::Failed(e) | Event::Disconnected(Some(e)) => panic!("{e}"),
                _ => {}
            }
        }
    }

    /// With a unit plugged in, on its Antenna Check screen:
    /// `cargo test --release real_unit -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn real_unit() {
        let (mut dev, port, info) = connect(&Target::Auto).unwrap();
        println!("{port}: {info:?}");
        let settle = || std::thread::sleep(Duration::from_millis(1500));
        let t = Instant::now();
        let start = dev.capture().unwrap();
        println!("screen read in {:?}", t.elapsed());
        let cal = dev.calibration().unwrap();
        println!("calibration: {cal}");
        for (f0, f1, n) in [(1_240_000_000, 1_300_000_000, 101), (50_000, 6_300_000_000, 201), (1_296_000_000, 1_296_000_000, 1)] {
            let t = Instant::now();
            let p = dev.scan(f0, f1, n).unwrap();
            let best = p.iter().map(Point::swr).fold(f64::INFINITY, f64::min);
            println!("scan {f0} to {f1}: {} points in {:?}, best SWR {best:.2}", p.len(), t.elapsed());
            assert!(p[0].f == f0 as f64 && p[p.len() - 1].f == f1 as f64);
        }
        println!("the screen's own sweep: {} points", dev.screen_sweep().unwrap().len());
        dev.touch(432, 752).unwrap(); // MENU
        dev.release().unwrap();
        settle();
        let menu = dev.capture().unwrap();
        assert_ne!(start, menu, "touch did nothing");
        dev.key('l', false).unwrap();
        settle();
        let moved = dev.capture().unwrap();
        assert_ne!(menu, moved, "the left key did nothing");
        dev.key('r', false).unwrap();
        settle();
        let back = dev.capture().unwrap();
        println!("left then right key: {} pixels differ from the menu before", menu.chunks(4).zip(back.chunks(4)).filter(|(a, b)| a != b).count());
        dev.key('m', false).unwrap();
        settle();
        assert_ne!(back, dev.capture().unwrap(), "the middle key did nothing");
        assert_eq!(dev.calibration().unwrap(), cal);
    }
}
