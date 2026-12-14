//! The three ways a sweep is drawn: SWR, return loss, and the Smith chart.

use crate::rf::{self, Point};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};

pub const ACCENT: Color32 = Color32::from_rgb(255, 210, 0);
pub const GOOD: Color32 = Color32::from_rgb(70, 215, 120);
pub const BAD: Color32 = Color32::from_rgb(255, 110, 90);
pub const MUTED: Color32 = Color32::from_gray(150);
const GRID: Color32 = Color32::from_gray(44);
const FRAME: Color32 = Color32::from_gray(80);
const PLOT_BG: Color32 = Color32::from_gray(10);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Swr,
    ReturnLoss,
    Smith,
}

/// Draws the sweep and says which point the pointer is nearest, if it is over the chart.
/// `marked` is drawn with a marker (the point the readout below is about).
pub fn show(ui: &mut Ui, kind: Kind, points: &[Point], size: Vec2, marked: Option<usize>) -> (egui::Response, Option<usize>) {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let painter = ui.painter_at(rect);
    if points.is_empty() {
        painter.rect(rect, 4.0, PLOT_BG, Stroke::new(1.0, GRID), StrokeKind::Inside);
        painter.text(rect.center(), Align2::CENTER_CENTER, "No sweep yet", FontId::proportional(15.0), MUTED);
        return (response, None);
    }
    let hover = response.hover_pos();
    let near = match kind {
        Kind::Smith => smith(&painter, rect, points, hover, marked),
        _ => xy(&painter, rect, kind, points, hover, marked),
    };
    (response, near)
}

/// A step of 1, 2 or 5 times a power of ten that gives about `want` divisions of `span`.
fn nice_step(span: f64, want: f64) -> f64 {
    let raw = (span / want).max(1e-12);
    let pow = 10f64.powf(raw.log10().floor());
    let m = raw / pow;
    pow * if m <= 1.0 { 1.0 } else if m <= 2.0 { 2.0 } else if m <= 5.0 { 5.0 } else { 10.0 }
}

fn xy(painter: &egui::Painter, rect: Rect, kind: Kind, points: &[Point], hover: Option<Pos2>, marked: Option<usize>) -> Option<usize> {
    let font = FontId::proportional(12.0);
    let plot = Rect::from_min_max(rect.min + vec2(48.0, 10.0), rect.max - vec2(14.0, 26.0));
    painter.rect_filled(plot, 0.0, PLOT_BG);

    let (f0, f1) = (points[0].f, points[points.len() - 1].f);
    let (fa, fb) = if f1 > f0 { (f0, f1) } else { (f0 - 0.5e6, f0 + 0.5e6) };
    let x_of = |f: f64| plot.left() + ((f - fa) / (fb - fa)) as f32 * plot.width();

    // the value drawn, and the range of the y axis (top, bottom)
    let value = |p: &Point| if kind == Kind::Swr { p.swr() } else { -p.return_loss() };
    let (top, bottom) = if kind == Kind::Swr {
        let worst = points.iter().map(|p| p.swr()).fold(1.0, f64::max);
        (*[1.5, 2.0, 3.0, 5.0, 10.0].iter().find(|&&m| worst <= m * 0.97).unwrap_or(&10.0), 1.0)
    } else {
        let deepest = points.iter().map(|p| p.return_loss()).fold(0.0, f64::max);
        (0.0, -*[20.0, 30.0, 40.0, 50.0, 60.0].iter().find(|&&m| deepest <= m * 0.97).unwrap_or(&60.0))
    };
    let y_of = |v: f64| plot.top() + ((top - v) / (top - bottom)) as f32 * plot.height();

    // grid and labels
    let ystep = if kind == Kind::Swr { if top <= 2.0 { 0.1 } else if top <= 3.0 { 0.5 } else { 1.0 } } else { 10.0 };
    let mut v = bottom;
    while v <= top + 1e-9 {
        let y = y_of(v);
        painter.hline(plot.x_range(), y, Stroke::new(1.0, GRID));
        let label = if kind == Kind::Swr { format!("{v:.1}") } else { format!("{v:.0}") };
        if kind != Kind::Swr || top > 2.0 || ((v * 10.0).round() as i64) % 2 == 0 || (v - 1.5).abs() < 1e-9 {
            painter.text(pos2(plot.left() - 6.0, y), Align2::RIGHT_CENTER, label, font.clone(), MUTED);
        }
        v += ystep;
    }
    let step = nice_step(fb - fa, (plot.width() / 110.0).max(2.0) as f64);
    let mut f = (fa / step).ceil() * step;
    while f <= fb + step * 1e-6 {
        let x = x_of(f);
        painter.vline(x, plot.y_range(), Stroke::new(1.0, GRID));
        painter.text(pos2(x, plot.bottom() + 5.0), Align2::CENTER_TOP, rf::mhz(f, step), font.clone(), MUTED);
        f += step;
    }

    // where a match stops being good enough
    let limits: &[(f64, &str)] = if kind == Kind::Swr { &[(1.5, "1.5"), (2.0, "2.0")] } else { &[(-rl_of_swr(1.5), "SWR 1.5"), (-rl_of_swr(2.0), "SWR 2")] };
    for &(v, label) in limits {
        if (v < top && v > bottom) || (kind == Kind::Swr && v <= top && v > bottom) {
            let y = y_of(v);
            dashed(painter, pos2(plot.left(), y), pos2(plot.right(), y), GOOD.gamma_multiply(0.55));
            if kind != Kind::Swr {
                painter.text(pos2(plot.right() - 4.0, y - 2.0), Align2::RIGHT_BOTTOM, label, FontId::proportional(11.0), GOOD.gamma_multiply(0.8));
            }
        }
    }

    // the trace
    let clip = painter.with_clip_rect(plot);
    let line: Vec<Pos2> = points.iter().map(|p| pos2(x_of(p.f), y_of(value(p).clamp(bottom.min(top) - 100.0, top.max(bottom) + 100.0)))).collect();
    if line.len() == 1 {
        clip.circle_filled(line[0], 3.5, ACCENT);
    } else {
        clip.line(line.clone(), Stroke::new(2.0, ACCENT));
    }
    painter.rect_stroke(plot, 0.0, Stroke::new(1.0, FRAME), StrokeKind::Inside);

    let near = hover.filter(|p| plot.expand(4.0).contains(*p)).map(|p| {
        (0..points.len()).min_by(|&a, &b| (line[a].x - p.x).abs().total_cmp(&(line[b].x - p.x).abs())).unwrap_or(0)
    });
    for (i, strong) in [(marked, false), (near, true)] {
        if let Some(i) = i.filter(|&i| i < line.len()) {
            let p = pos2(line[i].x, line[i].y.clamp(plot.top(), plot.bottom()));
            painter.vline(p.x, plot.y_range(), Stroke::new(1.0, if strong { Color32::from_gray(170) } else { Color32::from_gray(90) }));
            painter.circle(p, 4.5, PLOT_BG, Stroke::new(2.0, if strong { Color32::WHITE } else { ACCENT }));
        }
    }
    near
}

fn rl_of_swr(swr: f64) -> f64 {
    -20.0 * ((swr - 1.0) / (swr + 1.0)).log10()
}

fn dashed(painter: &egui::Painter, a: Pos2, b: Pos2, color: Color32) {
    let mut x = a.x;
    while x < b.x {
        painter.line_segment([pos2(x, a.y), pos2((x + 6.0).min(b.x), a.y)], Stroke::new(1.0, color));
        x += 11.0;
    }
}

fn smith(painter: &egui::Painter, rect: Rect, points: &[Point], hover: Option<Pos2>, marked: Option<usize>) -> Option<usize> {
    let r = (rect.width().min(rect.height()) / 2.0 - 16.0).max(20.0);
    let c = rect.center();
    let at = |re: f64, im: f64| pos2(c.x + re as f32 * r, c.y - im as f32 * r);
    let grid = Stroke::new(1.0, GRID);
    painter.circle(c, r, PLOT_BG, Stroke::new(1.0, FRAME));
    let clip = painter.with_clip_rect(Rect::from_center_size(c, Vec2::splat(2.0 * r + 2.0)));
    // circles of equal resistance, arcs of equal reactance
    for res in [0.2, 0.5, 1.0, 2.0, 5.0] {
        clip.circle_stroke(at(res / (1.0 + res), 0.0), r * (1.0 / (1.0 + res)) as f32, if res == 1.0 { Stroke::new(1.0, Color32::from_gray(70)) } else { grid });
    }
    for x in [0.2f64, 0.5, 1.0, 2.0, 5.0] {
        for sign in [1.0, -1.0] {
            let (cx, cy, rad) = (1.0, sign / x, 1.0 / x);
            let mut arc = Vec::new();
            for k in 0..=360 {
                let a = (k as f64).to_radians();
                let (re, im) = (cx + rad * a.cos(), cy + rad * a.sin());
                if re * re + im * im <= 1.0005 {
                    arc.push(at(re, im));
                } else if arc.len() > 1 {
                    clip.line(std::mem::take(&mut arc), grid);
                } else {
                    arc.clear();
                }
            }
            if arc.len() > 1 {
                clip.line(arc, grid);
            }
        }
    }
    clip.line_segment([at(-1.0, 0.0), at(1.0, 0.0)], Stroke::new(1.0, Color32::from_gray(70)));
    let small = FontId::proportional(11.0);
    painter.text(at(-1.0, 0.0) + vec2(-3.0, 0.0), Align2::RIGHT_CENTER, "0", small.clone(), MUTED);
    painter.text(at(0.0, 0.0) + vec2(3.0, 3.0), Align2::LEFT_TOP, "50", small.clone(), MUTED);
    painter.text(at(1.0, 0.0) + vec2(3.0, 0.0), Align2::LEFT_CENTER, "open", small.clone(), MUTED);
    painter.text(at(0.0, 1.0) + vec2(0.0, -2.0), Align2::CENTER_BOTTOM, "inductive", small.clone(), Color32::from_gray(110));
    painter.text(at(0.0, -1.0) + vec2(0.0, 2.0), Align2::CENTER_TOP, "capacitive", small, Color32::from_gray(110));

    let line: Vec<Pos2> = points.iter().map(|p| at(p.re.clamp(-1.5, 1.5), p.im.clamp(-1.5, 1.5))).collect();
    let trace = painter.with_clip_rect(rect);
    if line.len() > 1 {
        trace.line(line.clone(), Stroke::new(2.0, ACCENT));
    }
    trace.circle_filled(line[0], 3.0, ACCENT); // the low end of the sweep
    let near = hover.filter(|p| rect.contains(*p)).and_then(|p| {
        let i = (0..line.len()).min_by(|&a, &b| line[a].distance_sq(p).total_cmp(&line[b].distance_sq(p)))?;
        (line[i].distance(p) < 40.0).then_some(i)
    });
    for (i, strong) in [(marked, false), (near, true)] {
        if let Some(i) = i.filter(|&i| i < line.len()) {
            trace.circle(line[i], 4.5, PLOT_BG, Stroke::new(2.0, if strong { Color32::WHITE } else { ACCENT }));
        }
    }
    near
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_are_round() {
        assert_eq!(nice_step(10e6, 5.0), 2e6);
        assert_eq!(nice_step(4e6, 5.0), 1e6);
        assert_eq!(nice_step(6.25e9, 6.0), 2e9);
        assert!((rl_of_swr(2.0) - 9.542).abs() < 1e-3);
    }
}
