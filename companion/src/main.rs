//! DipStick Companion: the NanoVNA-F V3's screen, keys and sweeps on the computer, over USB.
#![cfg_attr(all(not(debug_assertions), target_os = "windows"), windows_subsystem = "windows")]

mod app;
mod charts;
mod cpu;
mod emu;
mod protocol;
mod rf;
mod sim;
mod worker;

use std::path::PathBuf;

const HELP: &str = "DipStick Companion

Shows the screen of a NanoVNA-F V3 running DipStick (V0.7 test 2 or later), presses its keys and
its touch screen, and runs sweeps from the computer.

  dipstick-companion                 find the unit and connect
  dipstick-companion --port NAME     use this serial port (COM5, /dev/ttyACM0, /dev/cu.usbmodem1234)
  dipstick-companion --demo          no unit: a made-up one with an example antenna, to look around
  dipstick-companion --sim [FILE]    no unit: a simulated board running this firmware file, or the
                                     built-in DipStick V0.7.2
       --board-check                 ... with the left key held at power-on
       --lmx                         ... with LMX2572 synthesizers instead of MAX2871
  dipstick-companion --ports         list the serial ports that might be the unit, and stop
";

fn main() -> eframe::Result {
    let mut options = app::Options { demo: false, sim: None, lmx: false, board_check: false, port: None, screenshot: None, chart: charts::Kind::Swr };
    let mut args = std::env::args().skip(1).peekable();
    while let Some(a) = args.next() {
        match a.as_str() {
            "--demo" => options.demo = true,
            "--sim" => {
                let file = args.next_if(|a| !a.starts_with("--"));
                options.sim = Some(file.map_or(worker::Firmware::BuiltIn, |f| worker::Firmware::File(f.into())));
            }
            "--board-check" => options.board_check = true,
            "--lmx" => options.lmx = true,
            "--port" => options.port = args.next(),
            "--screenshot" => options.screenshot = args.next().map(PathBuf::from),
            "--chart" => {
                options.chart = match args.next().as_deref() {
                    Some("smith") => charts::Kind::Smith,
                    Some("loss") => charts::Kind::ReturnLoss,
                    _ => charts::Kind::Swr,
                }
            }
            "--ports" => {
                for p in worker::candidate_ports() {
                    println!("{p}");
                }
                return Ok(());
            }
            _ => {
                print!("{HELP}");
                return Ok(());
            }
        }
    }
    let native = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("DipStick Companion")
            .with_inner_size([1180.0, 860.0])
            .with_min_inner_size([860.0, 600.0]),
        ..Default::default()
    };
    eframe::run_native("DipStick Companion", native, Box::new(|cc| Ok(Box::new(app::App::new(cc, options)))))
}
