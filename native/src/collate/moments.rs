//! Streaming population moments. Work relative to the first observation at
//! every scale. Keeping that origin as a Number lets us subtract integer
//! counters before rounding to f64, even for adjacent values above 2^53.
use super::{exact, Number, Op, Row, Value};
use std::io;

#[derive(Default)]
pub(super) struct Moments {
    origin: Option<(Number, Number)>,
    integer_sum: Option<i128>,
    total: f64,
    correction: f64,
    mx: f64,
    my: f64,
    xx: f64,
    yy: f64,
    xy: f64,
    residual: f64,
    line: Option<(f64, f64)>,
    m3: f64,
    m4: f64,
}

fn difference(value: Number, origin: Number) -> f64 {
    match (value, origin) {
        (Number::Int(a), Number::Int(b)) => (a - b) as f64,
        _ => value.float() - origin.float(),
    }
}

impl Moments {
    pub(super) fn push(&mut self, op: Op, count: u64, x: Number, y: Number) {
        if matches!(op, Op::Mean | Op::Uni) {
            // Keep an independent compensated total for avg. Adding our
            // origin back to the running mean loses digits near zero.
            let value = x.float();
            let total = self.total + value;
            self.correction += if self.total.abs() >= value.abs() {
                (self.total - total) + value
            } else {
                (value - total) + self.total
            };
            self.total = total;
            self.integer_sum = if count == 1 {
                Some(0)
            } else {
                self.integer_sum
            }
            .zip(x.integral())
            .and_then(|(sum, value)| sum.checked_add(value));
        }
        let (ox, oy) = *self.origin.get_or_insert((x, y));
        let n = count as f64;
        let x = difference(x, ox);
        let dx = x - self.mx;
        let step = dx / n;
        self.mx += step;

        // Welford update. Combining n-1 observations with a singleton
        // adds (n-1)/n times the outer product of their mean differences.
        let weight = (n - 1.) / n;
        let add_xx = dx * (dx * weight);
        if op == Op::Uni {
            // Update higher central moments before overwriting M2 and M3.
            self.m4 += add_xx * step * step * (n * n - 3. * n + 3.) + 6. * step * step * self.xx
                - 4. * step * self.m3;
            self.m3 += add_xx * step * (n - 2.) - 3. * step * self.xx;
        }
        let previous = self.xx;
        self.xx += add_xx;
        if !matches!(
            op,
            Op::Biv | Op::Covariance | Op::Correlation | Op::Regression
        ) {
            return;
        }
        let y = difference(y, oy);
        let dy = y - self.my;
        self.my += dy / n;
        if matches!(op, Op::Regression | Op::Biv) {
            // A tiny slope error times a large origin can swamp the
            // intercept even for a perfectly straight line. Keep its
            // direction only while every pair of offsets is collinear.
            if previous == 0. && self.xx > 0. && self.yy == 0. {
                self.line = Some((x, y));
            } else if let Some((run, rise)) = self.line {
                let product = x * rise;
                if !product.is_finite()
                    || product != y * run
                    || x.mul_add(rise, -product) != y.mul_add(run, -product)
                {
                    self.line = None;
                }
            }
        }
        if op == Op::Regression && self.line.is_none() {
            // Update the residual sum of squares directly. Subtracting
            // beta*Cxy from Cyy can erase the residual of a nearly exact fit.
            // With a constant predictor all variation in y is residual until
            // the first distinct x lets the fitted line pass through both means.
            if previous > 0. {
                let error = dy - (self.xy / previous) * dx;
                self.residual += weight * (previous / self.xx) * error * error;
            } else if self.xx == 0. {
                self.residual += weight * dy * dy;
            }
        }
        self.yy += dy * (dy * weight);
        self.xy += dx * (dy * weight);
    }

    fn mean(&self, n: u64, decimal: bool) -> Value {
        if let Some(sum) = self.integer_sum {
            if sum.unsigned_abs() >= 1 << 53 && sum % i128::from(n) == 0 {
                if let Some(mean) = Number::integer(sum / i128::from(n)) {
                    return Value::arithmetic_result(mean, decimal);
                }
            }
            return (sum as f64 / n as f64).into();
        }
        ((self.total + self.correction) / n as f64).into()
    }

    // An overloaded Perl value can enter a group after ordinary samples.
    // Only reconstruct the raw sums when crossing that interpreter boundary.
    pub(super) fn perl_sums(&self, n: u64) -> Value {
        let mean = self.origin.unwrap().0.float() + self.mx;
        let sum = mean * n as f64;
        Value::Array(vec![exact(sum), exact(self.xx + sum * mean)])
    }

    fn fit(&self) -> (f64, f64) {
        let (x, y) = self.origin.unwrap();
        // Keep low integer bits if two wide coordinates nearly cancel.
        let low = |v: Number| match v {
            Number::Int(i) => (i - (i as f64 as i128)) as f64,
            _ => 0.,
        };
        if let Some((run, rise)) = self.line {
            let slope = rise / run;
            // Recover the low part of the quotient before multiplying it
            // by the origin (e.g. a slope of 1/3 at a large timestamp).
            let remainder = (-slope).mul_add(run, rise) / run;
            let intercept = (-remainder).mul_add(x.float(), (-slope).mul_add(x.float(), y.float()))
                + (low(y) - slope * low(x));
            return (intercept, slope);
        }
        let slope = self.xy / self.xx;
        let intercept = (-slope).mul_add(x.float(), y.float())
            + ((low(y) + self.my) - slope * (low(x) + self.mx));
        (intercept, slope)
    }

    pub(super) fn result(&self, op: Op, count: u64, decimal: bool) -> io::Result<Value> {
        use Op::*;
        let n = count as f64;
        let variance = self.xx / n;
        let covariance = self.xy / n;
        let (ox, oy) = self.origin.unwrap();
        let mx = ox.float() + self.mx;
        let my = oy.float() + self.my;
        let correlation = || (self.xy / self.xx.sqrt() / self.yy.sqrt()).clamp(-1., 1.);
        Ok(match op {
            Mean => self.mean(count, decimal),
            // Preserve floating JSON spelling for a fractional raw moment.
            // This choice affects only rendering, never the calculated value.
            Variance if (variance + mx * mx).fract() != 0. => variance.into(),
            Variance => exact(variance),
            Stddev => variance.sqrt().into(),
            Covariance if (covariance + mx * my).fract() != 0. => covariance.into(),
            Covariance => exact(covariance),
            Correlation if self.xx > 0. && self.yy > 0. => correlation().into(),
            Regression if self.xx > 0. && count > 2 => {
                let (a, b) = self.fit();
                let se = (self.residual / (n - 2.) / self.xx).sqrt();
                Row::from([
                    ("alpha".into(), exact(a)),
                    ("beta".into(), exact(b)),
                    ("beta_se".into(), se.into()),
                    ("alpha_se".into(), (se * mx.hypot(variance.sqrt())).into()),
                ])
                .into()
            }
            Uni => {
                let stddev = variance.sqrt();
                let mut stats = Row::from([
                    ("count".into(), count.into()),
                    ("mean".into(), self.mean(count, decimal)),
                    ("variance".into(), variance.into()),
                    ("stddev".into(), stddev.into()),
                ]);
                if variance > 0. {
                    stats.insert(
                        "skewness".into(),
                        (self.m3 / n / (stddev * variance)).into(),
                    );
                    stats.insert(
                        "kurtosis".into(),
                        (self.m4 / n / (variance * variance)).into(),
                    );
                }
                stats.into()
            }
            Biv => {
                let corr = if self.xx > 0. && self.yy > 0. {
                    correlation().into()
                } else {
                    Value::Null
                };
                let mut stats = Row::from([
                    ("count".into(), count.into()),
                    ("covariance".into(), covariance.into()),
                    ("correlation".into(), corr),
                ]);
                if self.xx > 0. {
                    let (a, b) = self.fit();
                    stats.insert("beta".into(), b.into());
                    stats.insert("alpha".into(), a.into());
                }
                stats.into()
            }
            _ => return Err(io::Error::other("Illegal division by zero")),
        })
    }
}
