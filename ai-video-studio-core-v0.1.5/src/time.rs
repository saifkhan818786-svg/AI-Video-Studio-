//! Exact integer timeline arithmetic. No floating-point values anywhere.
//! REVIEW DRAFT by Claude: NOT COMPILED, NOT RUN (no Rust toolchain was available).
//! Expect small compile fixes; run `cargo test` in CI before trusting any of it.

use core::fmt;

/// 141,120,000 = 4 x 35,280,000. Exact for every V1 sequence frame rate and for
/// 8000..192000 Hz audio rates in common use (arithmetic checked in Python, see CLAUDE_ORIGINAL_REVIEW.md).
pub const TICKS_PER_SECOND: i64 = 141_120_000;
pub const MAX_DURATION_SECONDS: i64 = 100 * 60 * 60;
/// 50_803_200_000_000: matches `max_duration_ticks` in the schema and stays below 2^53.
pub const MAX_TICKS: i64 = TICKS_PER_SECOND * MAX_DURATION_SECONDS;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeError {
    ZeroDenominator,
    InvalidTimebase,
    NegativeDuration,
    Overflow,
    ExceedsProjectLimit,
    UnsupportedRate,
}

impl fmt::Display for TimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}", self)
    }
}
impl std::error::Error for TimeError {}

/// A tick count. i64 (matches SQLite INTEGER); the field is private so every value
/// has passed the +/- MAX_TICKS range check. Timeline rules decide where negatives are legal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Ticks(i64);

impl Ticks {
    pub fn new(v: i64) -> Result<Ticks, TimeError> {
        if !(-MAX_TICKS..=MAX_TICKS).contains(&v) {
            Err(TimeError::ExceedsProjectLimit)
        } else {
            Ok(Ticks(v))
        }
    }
    pub fn get(self) -> i64 {
        self.0
    }
    pub fn checked_add(self, o: Ticks) -> Result<Ticks, TimeError> {
        Ticks::new(self.0.checked_add(o.0).ok_or(TimeError::Overflow)?)
    }
    pub fn checked_sub(self, o: Ticks) -> Result<Ticks, TimeError> {
        Ticks::new(self.0.checked_sub(o.0).ok_or(TimeError::Overflow)?)
    }
}

/// Divide value * multiplier by divisor without forming the potentially overflowing
/// product. Preconditions: 0 <= value < divisor and divisor > 0.
fn mul_div_rem_small(value: u128, multiplier: u32, divisor: u128) -> (u128, u128) {
    let mut quotient = 0_u128;
    let mut remainder = 0_u128;
    let significant_bits = u32::BITS - multiplier.leading_zeros();

    for bit in (0..significant_bits).rev() {
        quotient *= 2;
        // Double the remainder modulo divisor without overflowing u128.
        if remainder >= divisor - remainder {
            remainder -= divisor - remainder;
            quotient += 1;
        } else {
            remainder += remainder;
        }

        if (multiplier & (1_u32 << bit)) != 0 {
            // Add value modulo divisor without overflowing u128.
            if remainder >= divisor - value {
                remainder -= divisor - value;
                quotient += 1;
            } else {
                remainder += value;
            }
        }
    }

    (quotient, remainder)
}

/// Signed rational seconds (num/den) to ticks, round-half-up. Source PTS values can be
/// negative (start offsets, B-frame delay), so negative numerators are allowed here.
/// Ties round toward positive infinity, including for negative values.
pub fn ratio_seconds_to_ticks(num: i128, den: i128) -> Result<Ticks, TimeError> {
    if den == 0 {
        return Err(TimeError::ZeroDenominator);
    }

    // Unsigned magnitudes handle i128::MIN without attempting an unrepresentable negation.
    let negative = (num < 0) ^ (den < 0);
    let numerator = num.unsigned_abs();
    let denominator = den.unsigned_abs();
    let (whole, fractional) = (numerator / denominator, numerator % denominator);
    let scale = TICKS_PER_SECOND as u32;

    let base = whole
        .checked_mul(scale as u128)
        .ok_or(TimeError::ExceedsProjectLimit)?;
    let (fractional_ticks, remainder) =
        mul_div_rem_small(fractional, scale, denominator);
    let mut magnitude = base
        .checked_add(fractional_ticks)
        .ok_or(TimeError::ExceedsProjectLimit)?;

    // For positive values, exact halves round up. For negative values, exact
    // halves stay toward zero so the signed result rounds toward +infinity.
    let round_up = if negative {
        remainder > denominator - remainder
    } else {
        remainder >= denominator - remainder
    };
    if round_up {
        magnitude = magnitude
            .checked_add(1)
            .ok_or(TimeError::ExceedsProjectLimit)?;
    }

    if magnitude > MAX_TICKS as u128 {
        return Err(TimeError::ExceedsProjectLimit);
    }
    let ticks = magnitude as i64;
    Ticks::new(if negative { -ticks } else { ticks })
}

/// Source timestamp (pts units of tb_num/tb_den seconds) to ticks.
/// Always convert from the ORIGINAL pts value; never chain conversions.
pub fn pts_to_ticks(pts: i64, tb_num: u32, tb_den: u32) -> Result<Ticks, TimeError> {
    if tb_num == 0 || tb_den == 0 {
        return Err(TimeError::InvalidTimebase);
    }
    ratio_seconds_to_ticks(pts as i128 * tb_num as i128, tb_den as i128)
}

/// Sequence frame rates allowed in V1 (must match the schema CHECK on project.fps_*).
pub const SEQUENCE_RATES: [(u32, u32); 8] = [
    (24000, 1001),
    (24, 1),
    (25, 1),
    (30000, 1001),
    (30, 1),
    (50, 1),
    (60000, 1001),
    (60, 1),
];

/// A validated sequence frame rate. The only way to build one is `new`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameRate {
    num: u32,
    den: u32,
}

impl FrameRate {
    pub fn new(num: u32, den: u32) -> Result<FrameRate, TimeError> {
        if SEQUENCE_RATES.contains(&(num, den)) {
            Ok(FrameRate { num, den })
        } else {
            Err(TimeError::UnsupportedRate)
        }
    }
    pub fn parts(&self) -> (u32, u32) {
        (self.num, self.den)
    }
    /// Exact ticks per frame (validated once, at construction, for every allowed rate).
    pub fn frame_ticks(&self) -> i64 {
        (TICKS_PER_SECOND as i128 * self.den as i128 / self.num as i128) as i64
    }
}

pub fn frames_to_ticks(frames: i64, rate: FrameRate) -> Result<Ticks, TimeError> {
    if frames < 0 {
        return Err(TimeError::NegativeDuration);
    }
    Ticks::new(
        frames
            .checked_mul(rate.frame_ticks())
            .ok_or(TimeError::Overflow)?,
    )
}

/// Index of the frame that contains time `t` (floor).
pub fn ticks_to_frame_floor(t: Ticks, rate: FrameRate) -> i64 {
    t.get().div_euclid(rate.frame_ticks())
}

pub fn is_frame_aligned(t: Ticks, rate: FrameRate) -> bool {
    t.get().rem_euclid(rate.frame_ticks()) == 0
}

/// A validated audio rate: must divide TICKS_PER_SECOND exactly (checked once, here).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioRate(u32);

impl AudioRate {
    pub fn new(hz: u32) -> Result<AudioRate, TimeError> {
        if hz == 0 || TICKS_PER_SECOND % (hz as i64) != 0 {
            Err(TimeError::UnsupportedRate)
        } else {
            Ok(AudioRate(hz))
        }
    }
    pub fn hz(&self) -> u32 {
        self.0
    }
    pub fn sample_ticks(&self) -> i64 {
        TICKS_PER_SECOND / self.0 as i64
    }
}

pub fn samples_to_ticks(samples: i64, rate: AudioRate) -> Result<Ticks, TimeError> {
    if samples < 0 {
        return Err(TimeError::NegativeDuration);
    }
    Ticks::new(
        samples
            .checked_mul(rate.sample_ticks())
            .ok_or(TimeError::Overflow)?,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constants_match_the_schema() {
        assert_eq!(TICKS_PER_SECOND, 141_120_000);
        assert_eq!(MAX_TICKS, 50_803_200_000_000);
    }

    #[test]
    fn every_sequence_rate_has_exact_frame_ticks() {
        for (n, d) in SEQUENCE_RATES {
            let r = FrameRate::new(n, d).unwrap();
            assert_eq!(
                r.frame_ticks() as i128 * n as i128,
                TICKS_PER_SECOND as i128 * d as i128
            );
        }
        assert_eq!(
            FrameRate::new(30000, 1001).unwrap().frame_ticks(),
            4_708_704
        );
    }

    #[test]
    fn unsupported_rates_are_rejected_consistently() {
        // v0.1 accepted 5 frames at 25000/1001 but rejected 1 and 3; validate the RATE once instead.
        assert_eq!(FrameRate::new(25000, 1001), Err(TimeError::UnsupportedRate));
        assert_eq!(FrameRate::new(120, 1), Err(TimeError::UnsupportedRate)); // not a V1 sequence rate
        assert_eq!(FrameRate::new(0, 1), Err(TimeError::UnsupportedRate));
    }

    #[test]
    fn audio_rates_exact_or_rejected() {
        for hz in [
            8000, 11025, 16000, 22050, 24000, 32000, 44100, 48000, 88200, 96000, 176400, 192000,
        ] {
            assert!(AudioRate::new(hz).is_ok(), "{hz}");
        }
        assert_eq!(AudioRate::new(384000), Err(TimeError::UnsupportedRate));
        assert_eq!(AudioRate::new(48000).unwrap().sample_ticks(), 2940);
        assert_eq!(AudioRate::new(44100).unwrap().sample_ticks(), 3200);
    }

    #[test]
    fn rounding_ties_go_toward_positive_infinity() {
        let t2 = 2 * TICKS_PER_SECOND as i128;
        assert_eq!(ratio_seconds_to_ticks(1, t2), Ok(Ticks(1))); //  0.5 ->  1
        assert_eq!(ratio_seconds_to_ticks(-1, t2), Ok(Ticks(0))); // -0.5 ->  0
        assert_eq!(ratio_seconds_to_ticks(-3, t2), Ok(Ticks(-1))); // -1.5 -> -1
        assert_eq!(
            ratio_seconds_to_ticks(1, 3 * TICKS_PER_SECOND as i128),
            Ok(Ticks(0))
        );
    }

    #[test]
    fn rounding_large_intermediates_without_false_overflow() {
        let large = i128::MAX / TICKS_PER_SECOND as i128;
        assert_eq!(
            ratio_seconds_to_ticks(large, large),
            Ok(Ticks(TICKS_PER_SECOND))
        );
        assert_eq!(
            ratio_seconds_to_ticks(-large, large),
            Ok(Ticks(-TICKS_PER_SECOND))
        );
    }

    #[test]
    fn scaling_near_i128_limits_without_false_overflow() {
        assert_eq!(
            ratio_seconds_to_ticks(i128::MAX, i128::MAX),
            Ok(Ticks(TICKS_PER_SECOND))
        );
        assert_eq!(
            ratio_seconds_to_ticks(i128::MIN, i128::MAX),
            Ok(Ticks(-TICKS_PER_SECOND))
        );
        assert_eq!(
            ratio_seconds_to_ticks(i128::MAX, i128::MAX - 1),
            Ok(Ticks(TICKS_PER_SECOND))
        );
        assert_eq!(
            ratio_seconds_to_ticks(i128::MIN, -i128::MAX),
            Ok(Ticks(TICKS_PER_SECOND))
        );
        assert_eq!(
            ratio_seconds_to_ticks(1, i128::MIN),
            Ok(Ticks(0))
        );
        assert_eq!(
            ratio_seconds_to_ticks(i128::MIN, i128::MIN),
            Ok(Ticks(TICKS_PER_SECOND))
        );
    }

    #[test]
    fn source_pts_including_negative_values() {
        assert_eq!(pts_to_ticks(90_000, 1, 90_000), Ok(Ticks(TICKS_PER_SECOND)));
        assert_eq!(pts_to_ticks(1, 1, 12_800), Ok(Ticks(11_025))); // exact at 141,120,000
        assert_eq!(pts_to_ticks(1, 1, 15_360), Ok(Ticks(9_188))); // 9187.5 tie -> up
        assert_eq!(pts_to_ticks(-1, 1, 15_360), Ok(Ticks(-9_187))); // -9187.5 tie -> toward +inf
        assert_eq!(pts_to_ticks(1, 1, 1_000_000), Ok(Ticks(141))); // 141.12 -> 141
    }

    #[test]
    fn enforces_the_100_hour_limit() {
        assert_eq!(
            ratio_seconds_to_ticks(MAX_DURATION_SECONDS as i128, 1),
            Ok(Ticks(MAX_TICKS))
        );
        assert_eq!(
            ratio_seconds_to_ticks(MAX_DURATION_SECONDS as i128 + 1, 1),
            Err(TimeError::ExceedsProjectLimit)
        );
        assert_eq!(
            Ticks::new(MAX_TICKS + 1),
            Err(TimeError::ExceedsProjectLimit)
        );
    }

    #[test]
    fn frame_helpers() {
        let r = FrameRate::new(30000, 1001).unwrap();
        let f = r.frame_ticks();
        assert!(is_frame_aligned(Ticks::new(10 * f).unwrap(), r));
        assert!(!is_frame_aligned(Ticks::new(10 * f + 1).unwrap(), r));
        assert_eq!(ticks_to_frame_floor(Ticks::new(10 * f + 1).unwrap(), r), 10);
        assert_eq!(frames_to_ticks(-1, r), Err(TimeError::NegativeDuration));
    }

    #[test]
    fn invalid_denominators_and_timebases() {
        assert_eq!(
            ratio_seconds_to_ticks(1, 0),
            Err(TimeError::ZeroDenominator)
        );
        assert_eq!(
            ratio_seconds_to_ticks(i128::MIN, -1),
            Err(TimeError::Overflow)
        );
        assert_eq!(pts_to_ticks(1, 0, 90_000), Err(TimeError::InvalidTimebase));
        assert_eq!(pts_to_ticks(1, 1, 0), Err(TimeError::InvalidTimebase));
    }
}
