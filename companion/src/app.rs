//! The window.

use crate::charts::{self, ACCENT, BAD, GOOD, Kind, MUTED};
use crate::emu::{KEY_LEFT, Setup};
use crate::protocol::{self, H, Info, W};
use crate::rf::{self, Point};
use crate::worker::{self, Event, Firmware, Req, Source, Target};
use eframe::egui::{self, Color32, RichText, Sense, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, vec2};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub struct Options {
    pub demo: bool,
    /// Start a simulated board with this firmware.
    pub sim: Option<Firmware>,
    pub lmx: bool,
    pub board_check: bool,
    pub port: Option<String>,
    /// Save a picture of the window here once it has something to show, then quit (for checking the program).
    pub screenshot: Option<PathBuf>,
    pub chart: Kind,
}

/// What to connect to instead of a unit.
#[derive(Clone, Copy, PartialEq)]
enum Sim {
    No,
    Antenna,
    Board,
}

enum Conn {
    Off,
    Connecting,
    On { port: String, info: Info },
}

const BANDS: &[(&str, f64, f64)] = &[
    ("160 m", 1.8, 2.0),
    ("80 m", 3.5, 4.0),
    ("40 m", 7.0, 7.3),
    ("20 m", 14.0, 14.35),
    ("15 m", 21.0, 21.45),
    ("10 m", 28.0, 29.7),
    ("6 m", 50.0, 54.0),
    ("2 m", 144.0, 148.0),
    ("70 cm", 420.0, 450.0),
    ("23 cm", 1240.0, 1300.0),
    ("13 cm", 2300.0, 2450.0),
    ("HF, 1 to 30", 1.0, 30.0),
    ("VHF and UHF, 30 to 1000", 30.0, 1000.0),
    ("Everything, 0.05 to 6300", 0.05, 6300.0),
];

pub struct App {
    tx: Sender<Req>,
    rx: Receiver<Event>,
    conn: Conn,
    ports: Vec<String>,
    chosen: Option<String>,
    simulate: Sim,
    /// Firmware for the simulated board, and the files opened so far.
    firmware: Firmware,
    files: Vec<PathBuf>,
    lmx: bool,
    board_check: bool,

    screen: Option<TextureHandle>,
    screen_rgba: Vec<u8>,
    screen_took: Option<Duration>,
    auto: bool,
    auto_secs: f32,
    touching: Option<(u16, u16)>,

    source: Source,
    start_mhz: String,
    stop_mhz: String,
    points: u32,
    repeat: bool,
    waiting: bool,
    kind: Kind,
    sweep: Vec<Point>,
    sweep_source: Source,
    sweep_took: Option<Duration>,
    calibration: String,
    pinned: Option<usize>,

    folder: PathBuf,
    message: Option<(String, bool)>,
    saved: Option<PathBuf>,

    shot: Option<PathBuf>,
    shot_done: Arc<Mutex<Option<Result<(), String>>>>,
    shot_asked: Option<Instant>,
    ready_since: Option<Instant>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, options: Options) -> Self {
        style(&cc.egui_ctx);
        let (tx, wrx) = channel();
        let (wtx, rx) = channel();
        let ctx = cc.egui_ctx.clone();
        std::thread::Builder::new()
            .name("unit".into())
            .spawn(move || worker::run(wrx, wtx, move || ctx.request_repaint()))
            .expect("could not start a thread");
        let folder = dirs::picture_dir().or_else(dirs::home_dir).unwrap_or_else(|| PathBuf::from(".")).join("DipStick");
        let mut app = Self {
            tx,
            rx,
            conn: Conn::Off,
            ports: Vec::new(),
            chosen: options.port.clone(),
            simulate: if options.sim.is_some() {
                Sim::Board
            } else if options.demo {
                Sim::Antenna
            } else {
                Sim::No
            },
            files: match &options.sim {
                Some(Firmware::File(p)) => vec![p.clone()],
                _ => Vec::new(),
            },
            firmware: options.sim.unwrap_or(Firmware::BuiltIn),
            lmx: options.lmx,
            board_check: options.board_check,
            screen: None,
            screen_rgba: Vec::new(),
            screen_took: None,
            auto: true,
            auto_secs: 2.0,
            touching: None,
            source: Source::Scan,
            start_mhz: "140".into(),
            stop_mhz: "150".into(),
            points: 201,
            repeat: false,
            waiting: false,
            kind: options.chart,
            sweep: Vec::new(),
            sweep_source: Source::Scan,
            sweep_took: None,
            calibration: String::new(),
            pinned: None,
            folder,
            message: None,
            saved: None,
            shot: options.screenshot,
            shot_done: Arc::new(Mutex::new(None)),
            shot_asked: None,
            ready_since: None,
        };
        app.send(Req::ListPorts);
        app.connect();
        if app.shot.is_some() && app.simulate != Sim::Board {
            app.start_sweep(); // so the picture has a chart in it
        }
        app
    }

    fn send(&self, req: Req) {
        let _ = self.tx.send(req);
    }

    fn connected(&self) -> bool {
        matches!(self.conn, Conn::On { .. })
    }

    fn connect(&mut self) {
        let target = match self.simulate {
            Sim::No => self.chosen.clone().map_or(Target::Auto, Target::Port),
            Sim::Antenna => Target::Demo,
            Sim::Board => Target::Board(self.firmware.clone(), Setup { lmx: self.lmx, held: if self.board_check { KEY_LEFT } else { 0 } }),
        };
        self.sweep.clear();
        self.pinned = None;
        self.waiting = false;
        self.screen = None;
        self.conn = Conn::Connecting;
        self.message = None;
        self.send(Req::Connect(target));
        self.send(Req::Auto(self.auto.then(|| Duration::from_secs_f32(self.auto_secs))));
    }

    /// Switch a simulated board on, or off and on again.
    fn switch_on(&mut self, board_check: bool) {
        self.simulate = Sim::Board;
        self.board_check = board_check;
        self.connect();
    }

    fn load_firmware(&mut self, path: PathBuf) {
        self.files.retain(|p| *p != path);
        self.files.insert(0, path.clone());
        self.files.truncate(8);
        self.firmware = Firmware::File(path);
        self.switch_on(false);
    }

    fn open_firmware(&mut self) {
        let picked = rfd::FileDialog::new().set_title("Firmware for the simulated NanoVNA-F V3").add_filter("Firmware", &["bin"]).add_filter("All files", &["*"]).pick_file();
        if let Some(p) = picked {
            self.load_firmware(p);
        }
    }

    /// The simulated board's firmware, synthesizers and power switch.
    fn board_menu(&mut self, ui: &mut Ui) {
        ui.set_min_width(290.0);
        ui.label(RichText::new("Simulated board, running firmware").color(MUTED));
        let mut pick = None;
        for f in std::iter::once(Firmware::BuiltIn).chain(self.files.iter().cloned().map(Firmware::File)) {
            let r = ui.radio(self.firmware == f, f.name());
            let r = if let Firmware::File(p) = &f { r.on_hover_text(p.display().to_string()) } else { r };
            if r.clicked() {
                pick = Some(f);
            }
        }
        if let Some(f) = pick {
            self.firmware = f;
            self.switch_on(false);
            ui.close();
        }
        if ui.button("Open a firmware file…").clicked() {
            ui.close();
            self.open_firmware();
        }
        ui.separator();
        ui.label(RichText::new("Synthesizers on the board").color(MUTED));
        ui.horizontal(|ui| {
            for (name, lmx) in [("MAX2871", false), ("LMX2572", true)] {
                if ui.radio(self.lmx == lmx, name).clicked() && self.lmx != lmx {
                    self.lmx = lmx;
                    if self.simulate == Sim::Board && self.connected() {
                        self.switch_on(self.board_check);
                    }
                }
            }
        });
        ui.separator();
        if ui.button("Switch on").clicked() {
            self.switch_on(false);
            ui.close();
        }
        if ui.button("Switch on with the left key held (board check)").clicked() {
            self.switch_on(true);
            ui.close();
        }
    }

    fn say(&mut self, text: impl Into<String>, error: bool) {
        self.message = Some((text.into(), error));
        self.saved = None;
    }

    /// The range typed in, in Hz, or what is wrong with it.
    fn range(&self) -> Result<(u64, u64), String> {
        let read = |s: &str, name: &str| s.trim().replace(',', ".").parse::<f64>().map_err(|_| format!("{name} is not a number."));
        let (a, b) = (read(&self.start_mhz, "Start")?, read(&self.stop_mhz, "Stop")?);
        if !(0.05..=6300.0).contains(&a) || !(0.05..=6300.0).contains(&b) {
            return Err("The unit covers 0.05 to 6300 MHz.".into());
        }
        if a > b {
            return Err("Start is above stop.".into());
        }
        Ok(((a * 1e6).round() as u64, (b * 1e6).round() as u64))
    }

    fn start_sweep(&mut self) {
        match self.source {
            Source::Screen => {
                self.waiting = true;
                self.send(Req::ScreenSweep);
            }
            Source::Scan => match self.range() {
                Ok((f0, f1)) => {
                    self.waiting = true;
                    self.send(Req::Scan { f0, f1, n: self.points });
                }
                Err(e) => {
                    self.repeat = false;
                    self.say(e, true);
                }
            },
        }
    }

    fn events(&mut self, ctx: &egui::Context) {
        while let Ok(event) = self.rx.try_recv() {
            match event {
                Event::Ports(p) => self.ports = p,
                Event::Connected { port, info } => {
                    self.conn = Conn::On { port, info };
                    self.message = None;
                }
                Event::Disconnected(why) => {
                    self.conn = Conn::Off;
                    self.waiting = false;
                    self.repeat = false;
                    self.touching = None;
                    if let Some(why) = why {
                        self.say(why, true);
                    }
                }
                Event::Screen { rgba, took } => {
                    let image = egui::ColorImage::from_rgba_unmultiplied([W, H], &rgba);
                    match &mut self.screen {
                        Some(t) => t.set(image, TextureOptions::LINEAR),
                        None => self.screen = Some(ctx.load_texture("screen", image, TextureOptions::LINEAR)),
                    }
                    self.screen_rgba = rgba;
                    self.screen_took = Some(took);
                }
                Event::Sweep { points, source, calibration, took } => {
                    if self.pinned.is_some_and(|i| i >= points.len()) || source != self.sweep_source {
                        self.pinned = None;
                    }
                    self.sweep = points;
                    self.sweep_source = source;
                    self.sweep_took = Some(took);
                    self.calibration = calibration;
                    self.waiting = false;
                    if self.repeat && source == self.source {
                        self.start_sweep();
                    }
                }
                Event::Failed(why) => {
                    self.waiting = false;
                    self.repeat = false;
                    self.say(why, true);
                }
            }
        }
    }

    fn keys(&mut self, ctx: &egui::Context) {
        if !self.connected() || ctx.egui_wants_keyboard_input() {
            return;
        }
        use egui::Key;
        let (left, right, push, back) = ctx.input(|i| {
            (
                i.key_pressed(Key::ArrowLeft),
                i.key_pressed(Key::ArrowRight),
                i.key_pressed(Key::Enter) || i.key_pressed(Key::Space),
                i.key_pressed(Key::Backspace) || i.key_pressed(Key::Escape),
            )
        });
        if left {
            self.send(Req::Key('l', false));
        }
        if right {
            self.send(Req::Key('r', false));
        }
        if push {
            self.send(Req::Key('m', false));
        }
        if back {
            self.send(Req::Key('m', true));
        }
    }

    fn top(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("DipStick").strong().color(ACCENT).size(17.0));
            ui.label(RichText::new("Companion").size(17.0));
            ui.add_space(14.0);
            match &self.conn {
                Conn::On { port, info } => {
                    let (port, info) = (port.clone(), info.clone());
                    ui.label(RichText::new("●").color(GOOD));
                    ui.label(info.firmware.clone());
                    ui.label(RichText::new(format!("{}  ·  {port}", info.synthesizers)).color(MUTED));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Disconnect").clicked() {
                            self.send(Req::Disconnect);
                        }
                        if self.simulate == Sim::Board {
                            ui.menu_button("Simulator  ⏷", |ui| self.board_menu(ui));
                        }
                    });
                }
                Conn::Connecting => {
                    ui.spinner();
                    ui.label("Looking for the unit…");
                }
                Conn::Off => {
                    ui.label(RichText::new("●").color(Color32::from_gray(90)));
                    ui.label("Not connected");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.menu_button("Simulator  ⏷", |ui| {
                            if ui.button("Example antenna").on_hover_text("A made-up unit with believable sweeps, to look around the program.").clicked() {
                                self.simulate = Sim::Antenna;
                                self.connect();
                                ui.close();
                            }
                            ui.separator();
                            self.board_menu(ui);
                        });
                        if ui.add(egui::Button::new(RichText::new("Connect").color(Color32::BLACK)).fill(ACCENT)).clicked() {
                            self.simulate = Sim::No;
                            self.connect();
                        }
                        let shown = self.chosen.clone().unwrap_or_else(|| "Find the unit automatically".into());
                        let combo = egui::ComboBox::from_id_salt("port").selected_text(shown).width(230.0).show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.chosen, None, "Find the unit automatically");
                            for p in &self.ports {
                                ui.selectable_value(&mut self.chosen, Some(p.clone()), p);
                            }
                        });
                        if combo.response.clicked() {
                            self.send(Req::ListPorts);
                        }
                    });
                }
            }
        });
    }

    fn status(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            match &self.message {
                None if self.simulate == Sim::Board && self.connected() => {
                    ui.label(RichText::new("Simulated board: its readings mean nothing. It starts like a new one: click the yellow crosses, or press any key to skip them.").color(Color32::from_gray(150)));
                }
                Some((text, error)) => {
                    ui.label(RichText::new(text).color(if *error { BAD } else { Color32::from_gray(210) }));
                }
                None => {
                    ui.label(RichText::new("Arrow keys: left and right key.  Enter: middle key.  Backspace: hold the middle key (back).").color(Color32::from_gray(120)));
                }
            }
            if let Some(path) = self.saved.clone()
                && ui.link("Show in folder").clicked() {
                    reveal(path.parent().unwrap_or(Path::new(".")));
                }
        });
    }

    fn unit(&mut self, ui: &mut Ui) {
        let on = self.connected();
        ui.add_space(4.0);
        // the unit's screen, as large as fits above the controls
        let room = ui.available_size() - vec2(0.0, 118.0);
        let scale = (room.x / W as f32).min(room.y / H as f32).max(0.2);
        let size = vec2(W as f32 * scale, H as f32 * scale);
        ui.vertical_centered(|ui| {
            let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
            let painter = ui.painter_at(rect);
            match &self.screen {
                Some(t) if on => {
                    painter.image(t.id(), rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
                }
                _ => {
                    painter.rect_filled(rect, 6.0, Color32::from_gray(8));
                    let text = if on { "Reading the screen…" } else { "The unit's screen appears here" };
                    painter.text(rect.center(), egui::Align2::CENTER_CENTER, text, egui::FontId::proportional(15.0), MUTED);
                }
            }
            painter.rect_stroke(rect, 2.0, Stroke::new(1.0, Color32::from_gray(70)), StrokeKind::Outside);
            // a press on the picture is a finger on the unit's screen
            let at = response.interact_pointer_pos().filter(|_| on && response.is_pointer_button_down_on()).map(|p| {
                let x = ((p.x - rect.left()) / scale).clamp(0.0, W as f32 - 1.0) as u16;
                let y = ((p.y - rect.top()) / scale).clamp(0.0, H as f32 - 1.0) as u16;
                (x, y)
            });
            match (at, self.touching) {
                (Some(now), was) => {
                    if was.is_none_or(|w| w.0.abs_diff(now.0) + w.1.abs_diff(now.1) >= 3) {
                        self.send(Req::Touch(now.0, now.1));
                        self.touching = Some(now);
                    }
                    ui.ctx().request_repaint();
                }
                (None, Some(_)) => {
                    self.send(Req::Release);
                    self.touching = None;
                }
                (None, None) => {}
            }
            if on && response.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
        });
        ui.add_space(8.0);
        ui.add_enabled_ui(on, |ui| {
            // the unit's three keys
            ui.columns(4, |c| {
                let key = |ui: &mut Ui, label: &str, tip: &str| ui.add_sized([ui.available_width(), 30.0], egui::Button::new(label)).on_hover_text(tip).clicked();
                if key(&mut c[0], "◀  Left", "The unit's left key (left arrow)") {
                    self.send(Req::Key('l', false));
                }
                if key(&mut c[1], "Middle", "The unit's middle key (Enter)") {
                    self.send(Req::Key('m', false));
                }
                if key(&mut c[2], "Back", "The middle key, held (Backspace)") {
                    self.send(Req::Key('m', true));
                }
                if key(&mut c[3], "Right  ▶", "The unit's right key (right arrow)") {
                    self.send(Req::Key('r', false));
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button("Save picture").on_hover_text("Saves the unit's screen as a PNG file.").clicked() {
                    self.save_picture();
                }
                if ui.button("Refresh").clicked() {
                    self.send(Req::Capture);
                }
                let mut changed = ui.checkbox(&mut self.auto, "every").changed();
                changed |= ui.add_enabled(self.auto, egui::DragValue::new(&mut self.auto_secs).range(0.5..=30.0).speed(0.1).suffix(" s")).changed();
                if changed {
                    self.send(Req::Auto(self.auto.then(|| Duration::from_secs_f32(self.auto_secs))));
                }
            });
            if let Some(t) = self.screen_took.filter(|_| self.simulate != Sim::Board) {
                ui.label(RichText::new(format!("Reading the screen takes {:.1} s; the unit pauses its sweep meanwhile.", t.as_secs_f32())).small().color(Color32::from_gray(120)));
            }
        });
    }

    fn sweep_panel(&mut self, ui: &mut Ui) {
        let on = self.connected();
        ui.add_space(4.0);
        ui.add_enabled_ui(on, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Measure").strong());
                let before = self.source;
                ui.selectable_value(&mut self.source, Source::Scan, "A range I choose");
                ui.selectable_value(&mut self.source, Source::Screen, "What the unit's screen is sweeping");
                if before != self.source {
                    self.repeat = false;
                }
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if self.source == Source::Scan {
                    ui.label("From");
                    ui.add(egui::TextEdit::singleline(&mut self.start_mhz).desired_width(74.0));
                    ui.label("to");
                    ui.add(egui::TextEdit::singleline(&mut self.stop_mhz).desired_width(74.0));
                    ui.label("MHz");
                    egui::ComboBox::from_id_salt("band").selected_text("Band").width(70.0).show_ui(ui, |ui| {
                        for &(name, a, b) in BANDS {
                            if ui.selectable_label(false, name).clicked() {
                                self.start_mhz = format!("{a}");
                                self.stop_mhz = format!("{b}");
                            }
                        }
                    });
                    ui.add_space(8.0);
                    ui.add(egui::DragValue::new(&mut self.points).range(2..=1001).suffix(" points"));
                    ui.add_space(8.0);
                }
                let label = if self.source == Source::Scan { "Scan" } else { "Read" };
                let go = ui.add_enabled(!self.waiting, egui::Button::new(RichText::new(label).color(Color32::BLACK)).fill(ACCENT).min_size(vec2(64.0, 0.0)));
                if go.clicked() {
                    self.start_sweep();
                }
                if ui.checkbox(&mut self.repeat, "Keep going").changed() && self.repeat && !self.waiting {
                    self.start_sweep();
                }
                if self.waiting {
                    ui.spinner();
                }
            });
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.kind, Kind::Swr, "SWR");
            ui.selectable_value(&mut self.kind, Kind::ReturnLoss, "Return loss");
            ui.selectable_value(&mut self.kind, Kind::Smith, "Smith chart");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_enabled_ui(!self.sweep.is_empty(), |ui| {
                    if ui.button("Save .s1p").on_hover_text("Touchstone file, for other RF programs.").clicked() {
                        self.save_sweep(true);
                    }
                    if ui.button("Save .csv").on_hover_text("A table for a spreadsheet.").clicked() {
                        self.save_sweep(false);
                    }
                });
            });
        });
        ui.add_space(4.0);
        let size = ui.available_size() - vec2(0.0, 128.0);
        let size = vec2(size.x.max(200.0), size.y.max(160.0));
        let (response, near) = charts::show(ui, self.kind, &self.sweep, size, self.pinned);
        if response.clicked() {
            self.pinned = near;
        }
        ui.add_space(8.0);
        self.readout(ui, near.or(self.pinned));
    }

    /// The numbers under the chart: the point under the pointer, or the pinned one, or the best.
    fn readout(&mut self, ui: &mut Ui, at: Option<usize>) {
        if self.sweep.is_empty() {
            ui.label(RichText::new("Connect the unit, choose a range and press Scan. Hover over the chart to read a point; click to keep it.").color(MUTED));
            return;
        }
        let step = if self.sweep.len() > 1 { (self.sweep[1].f - self.sweep[0].f).abs() } else { 1e3 };
        let best = rf::best(&self.sweep).copied();
        let (p, what) = match at.and_then(|i| self.sweep.get(i)) {
            Some(p) => (*p, "At the marker"),
            None => (best.unwrap_or(self.sweep[0]), "Best match"),
        };
        let (r, x) = p.z();
        let swr = p.swr();
        egui::Grid::new("readout").num_columns(5).spacing([28.0, 4.0]).show(ui, |ui| {
            let head = |ui: &mut Ui, s: &str| ui.label(RichText::new(s).small().color(MUTED));
            head(ui, what);
            head(ui, "SWR");
            head(ui, "Return loss");
            head(ui, "Impedance");
            head(ui, "Reactance as a part");
            ui.end_row();
            let big = |s: String| RichText::new(s).size(19.0).strong();
            ui.label(big(format!("{} MHz", rf::mhz(p.f, step.min(1e4)))));
            let colour = if swr <= 1.5 { GOOD } else if swr <= 2.0 { ACCENT } else { BAD };
            ui.label(big(if swr >= 999.0 { "over 999".into() } else { format!("{swr:.2}") }).color(colour));
            ui.label(big(format!("{:.1} dB", p.return_loss())));
            ui.label(big(if r.is_finite() { format!("{r:.1} {} j{:.1} Ω", if x < 0.0 { "−" } else { "+" }, x.abs()) } else { "open".into() }));
            ui.label(big(p.reactance_as_part()));
            ui.end_row();
        });
        ui.add_space(4.0);
        let mut notes = Vec::new();
        if let Some(b) = best {
            notes.push(format!("Best SWR {:.2} at {} MHz", b.swr(), rf::mhz(b.f, step.min(1e4))));
            if let Some((lo, hi)) = under_two(&self.sweep) {
                notes.push(format!("under 2:1 from {} to {} MHz", rf::mhz(lo, step.min(1e4)), rf::mhz(hi, step.min(1e4))));
            }
        }
        notes.push(format!("{} points", self.sweep.len()));
        if let Some(t) = self.sweep_took {
            notes.push(format!("{:.1} s", t.as_secs_f32()));
        }
        ui.label(RichText::new(notes.join("  ·  ")).color(Color32::from_gray(190)));
        let cal = protocol::describe_calibration(&self.calibration);
        if !cal.is_empty() {
            let raw = self.calibration.starts_with("none");
            ui.label(RichText::new(cal).small().color(if raw { BAD } else { MUTED }));
        }
    }

    fn stamp() -> String {
        chrono::Local::now().format("%Y%m%d-%H%M%S").to_string()
    }

    fn write(&mut self, name: String, data: Result<Vec<u8>, String>) {
        let path = self.folder.join(name);
        let done = data.and_then(|d| {
            std::fs::create_dir_all(&self.folder).map_err(|e| format!("{}: {e}", self.folder.display()))?;
            std::fs::write(&path, d).map_err(|e| format!("{}: {e}", path.display()))
        });
        match done {
            Ok(()) => {
                self.message = Some((format!("Saved {}", path.display()), false));
                self.saved = Some(path);
            }
            Err(e) => self.say(format!("Could not save: {e}"), true),
        }
    }

    fn save_picture(&mut self) {
        if self.screen_rgba.len() != W * H * 4 {
            self.say("There is no picture of the screen yet.", true);
            return;
        }
        let png = encode_png(W as u32, H as u32, &self.screen_rgba);
        self.write(format!("dipstick-{}.png", Self::stamp()), png);
    }

    fn save_sweep(&mut self, touchstone: bool) {
        let (f0, f1) = (self.sweep[0].f / 1e6, self.sweep[self.sweep.len() - 1].f / 1e6);
        let name = format!("sweep-{f0:.3}-{f1:.3}MHz-{}.{}", Self::stamp(), if touchstone { "s1p" } else { "csv" });
        let firmware = match &self.conn {
            Conn::On { info, .. } => info.firmware.clone(),
            _ => String::new(),
        };
        let note = format!("{firmware}\n{}\nSaved by DipStick Companion {}", protocol::describe_calibration(&self.calibration), chrono::Local::now().format("%Y-%m-%d %H:%M:%S"));
        let text = if touchstone { rf::to_s1p(&self.sweep, &note) } else { rf::to_csv(&self.sweep) };
        self.write(name, Ok(text.into_bytes()));
    }

    /// `--screenshot`: once there is a screen and a sweep to show, save the window and quit.
    fn self_portrait(&mut self, ctx: &egui::Context) {
        let Some(path) = self.shot.clone() else { return };
        if let Some(result) = self.shot_done.lock().unwrap().take() {
            if let Err(e) = result {
                eprintln!("screenshot: {e}");
                std::process::exit(1);
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(50));
        let failed = matches!(self.message, Some((_, true)));
        let board = self.simulate == Sim::Board;
        if self.screen.is_some() && (board || !self.sweep.is_empty()) || failed {
            self.ready_since.get_or_insert_with(Instant::now);
        }
        let ready = self.ready_since.is_some_and(|t| t.elapsed() > Duration::from_millis(if board { 5000 } else { 600 }));
        if ready && self.shot_asked.is_none() {
            self.shot_asked = Some(Instant::now());
            let done = self.shot_done.clone();
            let wake = ctx.clone();
            ctx.request_screenshot(move |image| {
                let bytes: Vec<u8> = image.pixels().iter().flat_map(|c| c.to_array()).collect();
                let result = encode_png(image.width() as u32, image.height() as u32, &bytes).and_then(|png| std::fs::write(&path, png).map_err(|e| e.to_string()));
                *done.lock().unwrap() = Some(result);
                wake.request_repaint();
            });
        }
        if self.shot_asked.is_some_and(|t| t.elapsed() > Duration::from_secs(10)) {
            eprintln!("screenshot: the window system never delivered the picture");
            std::process::exit(1);
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.events(&ctx);
        self.keys(&ctx);
        // a firmware file dropped on the window runs in the simulator
        let dropped = ctx.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_path_buf()));
        if let Some(path) = dropped {
            self.load_firmware(path);
        }
        egui::Panel::top("top").frame(bar()).show(ui, |ui| self.top(ui));
        egui::Panel::bottom("status").frame(bar()).show(ui, |ui| self.status(ui));
        egui::Panel::left("unit").resizable(true).default_size(392.0).size_range(300.0..=620.0).frame(pane()).show(ui, |ui| self.unit(ui));
        egui::CentralPanel::default().frame(pane()).show(ui, |ui| self.sweep_panel(ui));
        self.self_portrait(&ctx);
    }
}

fn bar() -> egui::Frame {
    egui::Frame::NONE.fill(Color32::from_gray(26)).inner_margin(egui::Margin::symmetric(12, 8))
}

fn pane() -> egui::Frame {
    egui::Frame::NONE.fill(Color32::from_gray(18)).inner_margin(egui::Margin::symmetric(12, 8))
}

fn style(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    let mut v = egui::Visuals::dark();
    v.panel_fill = Color32::from_gray(18);
    v.window_fill = Color32::from_gray(26);
    v.extreme_bg_color = Color32::from_gray(8);
    v.selection.bg_fill = ACCENT;
    v.selection.stroke = Stroke::new(1.0, Color32::BLACK);
    v.hyperlink_color = ACCENT;
    v.widgets.noninteractive.fg_stroke.color = Color32::from_gray(215);
    v.widgets.inactive.fg_stroke.color = Color32::from_gray(225);
    ctx.set_visuals_of(egui::Theme::Dark, v);
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = vec2(8.0, 6.0);
        s.spacing.button_padding = vec2(10.0, 5.0);
    });
}

/// The stretch around the best point where the SWR stays at or under 2.
fn under_two(points: &[Point]) -> Option<(f64, f64)> {
    let best = (0..points.len()).min_by(|&a, &b| points[a].mag().total_cmp(&points[b].mag()))?;
    if points[best].swr() > 2.0 {
        return None;
    }
    let (mut lo, mut hi) = (best, best);
    while lo > 0 && points[lo - 1].swr() <= 2.0 {
        lo -= 1;
    }
    while hi + 1 < points.len() && points[hi + 1].swr() <= 2.0 {
        hi += 1;
    }
    (hi > lo).then(|| (points[lo].f, points[hi].f))
}

fn encode_png(w: u32, h: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(rgba).map_err(|e| e.to_string())?;
    writer.finish().map_err(|e| e.to_string())?;
    Ok(out)
}

/// Open a folder in the system's file manager.
fn reveal(folder: &Path) {
    let program = if cfg!(target_os = "windows") { "explorer" } else if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    let _ = std::process::Command::new(program).arg(folder).spawn();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_two_to_one_stretch_is_the_one_around_the_best_point() {
        let at = |f: f64, swr: f64| Point { f, re: (swr - 1.0) / (swr + 1.0), im: 0.0 };
        let pts = [at(1.0, 3.0), at(2.0, 1.9), at(3.0, 1.2), at(4.0, 1.8), at(5.0, 2.5), at(6.0, 1.9)];
        assert_eq!(under_two(&pts), Some((2.0, 4.0)));
        assert_eq!(under_two(&[at(1.0, 3.0), at(2.0, 2.5)]), None);
    }

    #[test]
    fn a_png_is_a_png() {
        let png = encode_png(2, 1, &[255, 0, 0, 255, 0, 255, 0, 255]).unwrap();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    }
}
