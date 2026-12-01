//! Rainflow counting, ASTM E1049-85 (2017) section 5.4.4, with half cycles for the residue.

use serde::{Deserialize, Serialize};

/// One counted range.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cycle {
    /// Range (peak to valley), same unit as the history.
    pub range: f64,
    pub mean: f64,
    /// 1 for a full cycle, 0.5 for a half cycle.
    pub count: f64,
    /// Sample indices of the two reversals.
    pub start: usize,
    pub end: usize,
}

impl Cycle {
    pub fn amplitude(&self) -> f64 {
        0.5 * self.range
    }
}

/// Peaks and valleys (indices into `x`), first and last samples kept. Reversals smaller than
/// `gate` are filtered out first (hysteresis); `gate = 0` keeps every reversal.
pub fn turning_points(x: &[f64], gate: f64) -> Vec<usize> {
    let mut out: Vec<usize> = Vec::new();
    if x.is_empty() {
        return out;
    }
    if gate > 0.0 {
        // Hysteresis: a reversal counts once the signal has moved back by more than `gate`.
        let mut idx = vec![0usize];
        let mut dir = 0i8;
        let mut ext = 0usize;
        for i in 1..x.len() {
            match dir {
                0 => {
                    if (x[i] - x[0]).abs() > gate {
                        dir = if x[i] > x[0] { 1 } else { -1 };
                        ext = i;
                    }
                }
                1 => {
                    if x[i] >= x[ext] {
                        ext = i;
                    } else if x[ext] - x[i] > gate {
                        idx.push(ext);
                        dir = -1;
                        ext = i;
                    }
                }
                _ => {
                    if x[i] <= x[ext] {
                        ext = i;
                    } else if x[i] - x[ext] > gate {
                        idx.push(ext);
                        dir = 1;
                        ext = i;
                    }
                }
            }
        }
        if dir != 0 {
            idx.push(ext);
        }
        return idx;
    }
    for i in 0..x.len() {
        if let Some(&last) = out.last() {
            if x[i] == x[last] {
                continue;
            }
            if out.len() >= 2 {
                let prev = out[out.len() - 2];
                // Same direction as the last move: the last point was not a reversal.
                if (x[last] - x[prev]) * (x[i] - x[last]) > 0.0 {
                    out.pop();
                }
            }
        }
        out.push(i);
    }
    out
}

/// Rainflow count of the history `x`.
pub fn rainflow(x: &[f64], gate: f64) -> Vec<Cycle> {
    let tp = turning_points(x, gate);
    let mut cycles = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    let mk = |a: usize, b: usize, count: f64| Cycle {
        range: (x[a] - x[b]).abs(),
        mean: 0.5 * (x[a] + x[b]),
        count,
        start: a,
        end: b,
    };
    for &p in &tp {
        stack.push(p);
        while stack.len() >= 3 {
            let n = stack.len();
            let rx = (x[stack[n - 1]] - x[stack[n - 2]]).abs();
            let ry = (x[stack[n - 2]] - x[stack[n - 3]]).abs();
            if rx < ry {
                break;
            }
            if n == 3 {
                // Y contains the starting point: half cycle, drop the start.
                cycles.push(mk(stack[0], stack[1], 0.5));
                stack.remove(0);
            } else {
                cycles.push(mk(stack[n - 3], stack[n - 2], 1.0));
                let last = stack[n - 1];
                stack.truncate(n - 3);
                stack.push(last);
            }
        }
    }
    for w in stack.windows(2) {
        cycles.push(mk(w[0], w[1], 0.5));
    }
    cycles
}

/// Counts summed per distinct range (ranges equal within `tol` merged), sorted by range.
pub fn histogram(cycles: &[Cycle], tol: f64) -> Vec<(f64, f64)> {
    let mut h: Vec<(f64, f64)> = Vec::new();
    for c in cycles {
        match h.iter_mut().find(|(r, _)| (r - c.range).abs() <= tol) {
            Some(e) => e.1 += c.count,
            None => h.push((c.range, c.count)),
        }
    }
    h.sort_by(|a, b| a.0.total_cmp(&b.0));
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn astm_e1049_example() {
        // ASTM E1049 Fig. 6 (rainflow example): -2 1 -3 5 -1 3 -4 4 -2.
        let x = [-2.0, 1.0, -3.0, 5.0, -1.0, 3.0, -4.0, 4.0, -2.0];
        let h = histogram(&rainflow(&x, 0.0), 1e-9);
        // ASTM E1049 rainflow result (Fig. 6): range 9: 0.5, 8: 1.0, 6: 0.5, 4: 1.5, 3: 0.5,
        // nothing at 10, 7 and 5; 8 reversals, 4 cycles in all.
        let want = [(3.0, 0.5), (4.0, 1.5), (6.0, 0.5), (8.0, 1.0), (9.0, 0.5)];
        assert_eq!(h, want);
        assert_eq!(h.iter().map(|x| x.1).sum::<f64>(), 4.0);
    }

    #[test]
    fn turning_points_drop_ramps_and_plateaus() {
        let x = [0.0, 1.0, 2.0, 2.0, 1.0, 1.5, 3.0, 0.0];
        assert_eq!(turning_points(&x, 0.0), vec![0, 2, 4, 6, 7]);
        // The 2 -> 1 -> 3 wiggle (reversal 1.0) disappears inside a gate of 1.2.
        assert_eq!(turning_points(&x, 1.2), vec![0, 6, 7]);
    }
}
