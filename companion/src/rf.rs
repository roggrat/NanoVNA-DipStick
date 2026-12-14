//! What a reflection reading means: SWR, return loss, impedance. And the files a sweep is saved as.

use std::fmt::Write as _;

/// One point of a sweep: the frequency in Hz and the reflection coefficient.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub f: f64,
    pub re: f64,
    pub im: f64,
}

pub const Z0: f64 = 50.0;

impl Point {
    pub fn mag(&self) -> f64 {
        (self.re * self.re + self.im * self.im).sqrt()
    }

    /// Standing wave ratio; a reflection of 1 or more has none, and reads as 999.
    pub fn swr(&self) -> f64 {
        let m = self.mag();
        if m >= 0.998 { 999.0 } else { (1.0 + m) / (1.0 - m) }
    }

    /// Return loss in dB, as a positive number (larger is a better match).
    pub fn return_loss(&self) -> f64 {
        let m = self.mag();
        if m <= 1e-6 { 120.0 } else { -20.0 * m.log10() }
    }

    /// Resistance and reactance in ohms.
    pub fn z(&self) -> (f64, f64) {
        let d = (1.0 - self.re) * (1.0 - self.re) + self.im * self.im;
        if d < 1e-12 {
            return (f64::INFINITY, 0.0);
        }
        (Z0 * (1.0 - self.re * self.re - self.im * self.im) / d, Z0 * 2.0 * self.im / d)
    }

    /// The reactance as a part: "12.3 pF" or "45.6 nH".
    pub fn reactance_as_part(&self) -> String {
        let (_, x) = self.z();
        let w = 2.0 * std::f64::consts::PI * self.f;
        if !x.is_finite() || w <= 0.0 || x.abs() < 1e-9 {
            return String::new();
        }
        if x > 0.0 {
            engineering(x / w, "H")
        } else {
            engineering(-1.0 / (w * x), "F")
        }
    }
}

/// 1.5e-9, "H" -> "1.50 nH"
pub fn engineering(v: f64, unit: &str) -> String {
    let steps = [(1e-15, "f"), (1e-12, "p"), (1e-9, "n"), (1e-6, "µ"), (1e-3, "m"), (1.0, "")];
    let mut pick = steps[0];
    for s in steps {
        if v.abs() >= s.0 {
            pick = s;
        }
    }
    let x = v / pick.0;
    let dec = if x.abs() >= 100.0 { 0 } else if x.abs() >= 10.0 { 1 } else { 2 };
    format!("{x:.dec$} {}{unit}", pick.1)
}

/// A frequency in Hz as MHz with as many decimals as the sweep's step needs.
pub fn mhz(f: f64, step: f64) -> String {
    let dec = if step >= 1e6 { 1 } else if step >= 1e5 { 2 } else if step >= 1e4 { 3 } else if step >= 1e3 { 4 } else { 6 };
    format!("{:.dec$}", f / 1e6)
}

pub fn best(points: &[Point]) -> Option<&Point> {
    points.iter().min_by(|a, b| a.mag().total_cmp(&b.mag()))
}

pub fn to_csv(points: &[Point]) -> String {
    let mut s = String::from("frequency_hz,s11_real,s11_imag,swr,return_loss_db,r_ohm,x_ohm\n");
    for p in points {
        let (r, x) = p.z();
        let _ = writeln!(s, "{:.0},{:.6},{:.6},{:.4},{:.3},{:.3},{:.3}", p.f, p.re, p.im, p.swr(), p.return_loss(), r, x);
    }
    s
}

/// Touchstone, one port, real and imaginary parts, 50 ohms.
pub fn to_s1p(points: &[Point], note: &str) -> String {
    let mut s = String::new();
    for l in note.lines() {
        let _ = writeln!(s, "! {l}");
    }
    s.push_str("# Hz S RI R 50\n");
    for p in points {
        let _ = writeln!(s, "{:.0} {:.6} {:.6}", p.f, p.re, p.im);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_matched_load_and_a_two_to_one() {
        let p = Point { f: 1e6, re: 0.0, im: 0.0 };
        assert!((p.swr() - 1.0).abs() < 1e-9);
        assert_eq!(p.z(), (50.0, 0.0));
        let p = Point { f: 1e6, re: 1.0 / 3.0, im: 0.0 }; // 100 ohms
        assert!((p.swr() - 2.0).abs() < 1e-9);
        assert!((p.z().0 - 100.0).abs() < 1e-9);
        assert!((p.return_loss() - 9.542).abs() < 1e-3);
    }

    #[test]
    fn an_open_end_has_no_swr_to_speak_of() {
        let p = Point { f: 1e6, re: 1.0, im: 0.0 };
        assert_eq!(p.swr(), 999.0);
        assert!(p.z().0.is_infinite());
    }

    #[test]
    fn reactance_reads_as_a_part() {
        // +j50 ohms at 10 MHz is 796 nH; -j50 is 318 pF
        let up = Point { f: 10e6, re: 0.0, im: 1.0 };
        assert_eq!(up.reactance_as_part(), "796 nH");
        let down = Point { f: 10e6, re: 0.0, im: -1.0 };
        assert_eq!(down.reactance_as_part(), "318 pF");
    }

    #[test]
    fn files() {
        let pts = [Point { f: 145e6, re: 0.1, im: -0.2 }];
        assert!(to_s1p(&pts, "a\nb").starts_with("! a\n! b\n# Hz S RI R 50\n145000000 0.100000 -0.200000\n"));
        assert_eq!(to_csv(&pts).lines().count(), 2);
        assert_eq!(mhz(145.5e6, 40e3), "145.500");
    }
}
