//! The small neural correction: a 10-16-5 multilayer perceptron (tanh hidden and output),
//! weights trained by evolution strategies (train.rs).

use serde::{Deserialize, Serialize};

/// Inputs and outputs of the residual net (catch v2; catch v3 does not use it).
pub const NET_IN: usize = 10;
pub const NET_OUT: usize = 5;

pub const HIDDEN: usize = 16;
pub const NET_SIZE: usize = NET_IN * HIDDEN + HIDDEN + HIDDEN * NET_OUT + NET_OUT;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Net {
    pub w: Vec<f64>,
}

impl Net {
    pub fn zeros() -> Self {
        Net { w: vec![0.0; NET_SIZE] }
    }
    pub fn forward(&self, x: &[f64; NET_IN]) -> [f64; NET_OUT] {
        let w = &self.w;
        let mut h = [0.0; HIDDEN];
        let b1 = NET_IN * HIDDEN;
        for j in 0..HIDDEN {
            let mut s = w[b1 + j];
            for i in 0..NET_IN {
                s += w[j * NET_IN + i] * x[i].clamp(-4.0, 4.0);
            }
            h[j] = s.tanh();
        }
        let w2 = b1 + HIDDEN;
        let b2 = w2 + HIDDEN * NET_OUT;
        let mut y = [0.0; NET_OUT];
        for k in 0..NET_OUT {
            let mut s = w[b2 + k];
            for j in 0..HIDDEN {
                s += w[w2 + k * HIDDEN + j] * h[j];
            }
            y[k] = s.tanh();
        }
        y
    }
}
