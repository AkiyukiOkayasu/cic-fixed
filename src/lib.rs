//! # cic-fixed
//!
//! A CIC filter implementation for fixed point numbers.  
//! Implemented for use in converting PDM to PCM.  
//!
//! ## Example
//!
//! ```rust
//! use cic_fixed::CicDecimationFilter;
//!
//! let mut filter = CicDecimationFilter::<4, 2>::new();
//! let result = filter.process_sample(0);
//! assert!(result.is_none());
//! let result = filter.process_sample(1);
//! assert!(result.is_none());
//! let result = filter.process_sample(2);
//! assert!(result.is_none());
//! let result = filter.process_sample(3);
//! assert!(result.is_some());
//! assert_eq!(result.unwrap(), 10);
//! ```
//!
//! For PDM to PCM conversion, process whole decimation frames with
//! [`CicDecimationFilter::process_block`] instead of calling
//! [`CicDecimationFilter::process_sample`] for every bit.
//! It removes the per-sample decimation branch and keeps the integrator state in registers.
//!
//! ## Input and output
//!
//! Input samples are `i32`. Convert each PDM bit to -1 or 1 before filtering.
//! The filter output is scaled by M^N, so a PDM stream mapped to -1/+1 has an output
//! range of +/-M^N. Shift the result to the target PCM word width.
//! Arithmetic wraps on overflow; choose M and N so the output range fits in `i32`.
//!
#![cfg_attr(not(test), no_std)]
#![deny(missing_docs)]

/// CIC decimation filter.  
/// - `M` - Decimation factor  
/// - `N` - Number of stages  
pub struct CicDecimationFilter<const M: usize, const N: usize> {
    /// Counts down so the hot path compares against zero; `1` means the next sample produces output.
    countdown: usize,
    integrators: [i32; N],
    differentiators: [i32; N],
}

impl<const M: usize, const N: usize> CicDecimationFilter<M, N> {
    /// Creates a filter with zeroed state.
    ///
    /// `M` must be greater than 0 and `N` at least 1.
    ///
    /// # Panics
    ///
    /// Panics if `M` or `N` is 0.
    #[must_use]
    pub const fn new() -> Self {
        assert!(M > 0, "M (decimation factor) must be greater than 0. Without decimation, the CIC filter does not perform as an LPF.");
        assert!(N > 0, "N (number of stages) must be greater than 0");

        Self {
            countdown: M,
            integrators: [0; N],
            differentiators: [0; N],
        }
    }

    /// Process one input sample and return the output when the decimator is ready.
    ///
    /// # Arguments
    ///
    /// * `input` - The input sample. Map PDM bits to -1 or 1.
    ///
    /// # Returns
    ///
    /// `Some(output)` once every `M` input samples, otherwise `None`.
    /// The output range is Input range * (M^N). For example, if Input range is +/-1, M is 4, and N is 2, the output range is +/-16.
    /// Arithmetic wraps on overflow.
    #[inline]
    #[must_use]
    pub fn process_sample(&mut self, input: i32) -> Option<i32> {
        let output = integrate(&mut self.integrators, input);

        self.countdown -= 1;
        if self.countdown == 0 {
            self.countdown = M;
            Some(differentiate(&mut self.differentiators, output))
        } else {
            None
        }
    }

    /// Process whole decimation frames in `input` and write one output per frame to `output`.
    ///
    /// The function consumes `written * M` input samples.
    /// A trailing partial frame is not processed; pass it again with the next block.
    /// Frames that do not fit in `output` are not consumed.
    /// The filter must be at a frame boundary. Finish a frame left pending by
    /// [`Self::process_sample`] before calling this method.
    /// This is the fastest path for block oriented processing such as a PDM to PCM conversion.
    ///
    /// # Arguments
    ///
    /// * `input` - Input samples.
    /// * `output` - Output buffer. One value is written per complete frame, up to the buffer length.
    ///
    /// # Returns
    ///
    /// The number of outputs written.
    ///
    /// # Panics
    ///
    /// Panics in debug builds if the filter is not at a frame boundary.
    ///
    /// # Example
    ///
    /// ```
    /// use cic_fixed::CicDecimationFilter;
    ///
    /// let mut filter = CicDecimationFilter::<4, 2>::new();
    /// let mut pcm = [0; 2];
    /// let written = filter.process_block(&[1; 8], &mut pcm);
    /// assert_eq!(written, 2);
    /// assert_eq!(pcm, [10, 16]);
    /// ```
    #[inline]
    #[must_use]
    pub fn process_block(&mut self, input: &[i32], output: &mut [i32]) -> usize {
        debug_assert_eq!(self.countdown, M, "process_block requires a frame boundary");

        let mut written = 0;
        let (frames, _) = input.as_chunks::<M>();
        for (frame, out) in frames.iter().zip(output.iter_mut()) {
            let integrated = integrate_frame(&mut self.integrators, frame);
            *out = differentiate(&mut self.differentiators, integrated);
            written += 1;
        }
        written
    }

    /// Returns the number of bits increased by passing through the CIC decimation filter.
    ///
    /// The bit increase by the CIC decimation filter can be expressed by the following equation.
    ///
    /// `ceil(log2(M)) * N`
    ///
    /// M is the decimation factor and N is the number of stages.
    /// This is an upper bound that is exact when M is a power of two.
    ///
    /// # Example
    ///
    /// ```
    /// use cic_fixed::CicDecimationFilter;
    ///
    /// let filter = CicDecimationFilter::<64, 3>::new();
    /// assert_eq!(filter.bit_growth(), 18);
    /// ```
    #[must_use]
    pub const fn bit_growth(&self) -> u32 {
        M.next_power_of_two().ilog2() * N as u32
    }
}

impl<const M: usize, const N: usize> Default for CicDecimationFilter<M, N> {
    fn default() -> Self {
        Self::new()
    }
}

/// Integrate one input sample through all stages.
#[inline(always)]
fn integrate<const N: usize>(states: &mut [i32; N], mut input: i32) -> i32 {
    for state in states.iter_mut() {
        *state = state.wrapping_add(input);
        input = *state;
    }
    input
}

/// Differentiate one input sample through all stages.
#[inline(always)]
fn differentiate<const N: usize>(states: &mut [i32; N], mut input: i32) -> i32 {
    for state in states.iter_mut() {
        let previous = input;
        input = input.wrapping_sub(*state);
        *state = previous;
    }
    input
}

/// Integrate a whole frame through all stages.
///
/// Unrolling keeps the stage states in registers and amortizes the loop overhead,
/// which matters on Cortex-M0+ where the arithmetic is a serial add chain.
#[inline(always)]
fn integrate_frame<const M: usize, const N: usize>(states: &mut [i32; N], input: &[i32; M]) -> i32 {
    let mut integrators = *states;
    let mut output = 0;
    let mut i = 0;

    while i + 4 <= M {
        let _ = integrate(&mut integrators, input[i]);
        let _ = integrate(&mut integrators, input[i + 1]);
        let _ = integrate(&mut integrators, input[i + 2]);
        output = integrate(&mut integrators, input[i + 3]);
        i += 4;
    }
    while i < M {
        output = integrate(&mut integrators, input[i]);
        i += 1;
    }

    *states = integrators;
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cic_decimation_test() {
        let mut filter = CicDecimationFilter::<4, 2>::new();
        let result = filter.process_sample(0);
        assert!(result.is_none());
        let result = filter.process_sample(1);
        assert!(result.is_none());
        let result = filter.process_sample(2);
        assert!(result.is_none());
        let result = filter.process_sample(3);
        assert!(result.is_some());
        assert_eq!(result.unwrap(), 10);

        let result = filter.process_sample(2);
        assert!(result.is_none());
        let result = filter.process_sample(-1);
        assert!(result.is_none());
        let result = filter.process_sample(-2);
        assert!(result.is_none());
        let result = filter.process_sample(1);
        assert!(result.is_some());
        assert_eq!(result.unwrap(), 16);

        let result = filter.process_sample(2);
        assert!(result.is_none());
        let result = filter.process_sample(-1);
        assert!(result.is_none());
        let result = filter.process_sample(-2);
        assert!(result.is_none());
        let result = filter.process_sample(1);
        assert!(result.is_some());
        assert_eq!(result.unwrap(), 0);

        let result = filter.process_sample(2);
        assert!(result.is_none());
        let result = filter.process_sample(-1);
        assert!(result.is_none());
        let result = filter.process_sample(-2);
        assert!(result.is_none());
        let result = filter.process_sample(1);
        assert!(result.is_some());
        assert_eq!(result.unwrap(), 0);

        let result = filter.process_sample(0);
        assert!(result.is_none());
        let result = filter.process_sample(1);
        assert!(result.is_none());
        let result = filter.process_sample(2);
        assert!(result.is_none());
        let result = filter.process_sample(3);
        assert!(result.is_some());
        assert_eq!(result.unwrap(), 8);

        let result = filter.process_sample(3);
        assert!(result.is_none());
        let result = filter.process_sample(3);
        assert!(result.is_none());
        let result = filter.process_sample(-2);
        assert!(result.is_none());
        let result = filter.process_sample(1);
        assert!(result.is_some());
        assert_eq!(result.unwrap(), 32);
    }

    #[test]
    fn process_block_matches_process_sample() {
        let input: [i32; 32] = core::array::from_fn(|i| (i as i32 % 7) - 3);
        let mut by_sample = CicDecimationFilter::<4, 2>::new();
        let mut by_block = CicDecimationFilter::<4, 2>::new();

        let mut expected = [0; 8];
        let mut n = 0;
        for &x in &input {
            if let Some(y) = by_sample.process_sample(x) {
                expected[n] = y;
                n += 1;
            }
        }

        let mut actual = [0; 8];
        let written = by_block.process_block(&input, &mut actual);
        assert_eq!(written, 8);
        assert_eq!(actual, expected);
    }

    fn assert_block_matches_sample<const M: usize, const N: usize>(input: &[i32]) {
        let mut by_sample = CicDecimationFilter::<M, N>::new();
        let mut expected = Vec::new();
        for &x in input {
            if let Some(y) = by_sample.process_sample(x) {
                expected.push(y);
            }
        }

        let mut by_block = CicDecimationFilter::<M, N>::new();
        let mut block = vec![0; input.len() / M];
        let written = by_block.process_block(input, &mut block);
        assert_eq!(written, block.len());
        assert_eq!(block, expected);
    }

    #[test]
    fn block_handles_unroll_remainders() {
        let input: Vec<i32> = (0..63).map(|i| (i % 5) - 2).collect();
        assert_block_matches_sample::<1, 2>(&input[..21]);
        assert_block_matches_sample::<3, 2>(&input[..21]);
        assert_block_matches_sample::<7, 3>(&input);
        assert_block_matches_sample::<32, 3>(&input);
        let input: Vec<i32> = (0..64 * 3).map(|i| (i % 5) - 2).collect();
        assert_block_matches_sample::<64, 5>(&input);
    }

    #[test]
    fn process_block_writes_up_to_output_length() {
        let mut filter = CicDecimationFilter::<4, 2>::new();
        let input = [1; 16];
        let mut output = [0; 2];
        assert_eq!(filter.process_block(&input, &mut output), 2);
        assert_eq!(output, [10, 16]);

        let mut output = [0; 2];
        assert_eq!(filter.process_block(&input[8..], &mut output), 2);
        assert_eq!(output, [16, 16]);
    }

    #[test]
    fn process_block_leaves_partial_frame_for_next_call() {
        let stream: Vec<i32> = (0..128).map(|i| (i % 5) - 2).collect();
        let mut reference = CicDecimationFilter::<64, 5>::new();
        let mut expected = [0; 2];
        assert_eq!(reference.process_block(&stream, &mut expected), 2);

        let mut filter = CicDecimationFilter::<64, 5>::new();
        let mut first = [0; 1];
        assert_eq!(filter.process_block(&stream[..70], &mut first), 1);
        assert_eq!(first[0], expected[0]);

        // The 6 sample tail of the first buffer is prepended to the next block.
        let mut next = [0; 64];
        next[..6].copy_from_slice(&stream[64..70]);
        next[6..].copy_from_slice(&stream[70..128]);
        let mut second = [0; 1];
        assert_eq!(filter.process_block(&next, &mut second), 1);
        assert_eq!(second[0], expected[1]);
    }

    #[test]
    fn single_stage_block() {
        let mut filter = CicDecimationFilter::<4, 1>::new();
        let input = [1, 2, 3, 4, -1, -2, -3, -4];
        let mut output = [0; 2];
        assert_eq!(filter.process_block(&input, &mut output), 2);
        assert_eq!(output, [10, -10]);
    }

    #[test]
    fn block_can_follow_whole_frame_sample() {
        let mut by_block = CicDecimationFilter::<4, 2>::new();
        let mut reference = CicDecimationFilter::<4, 2>::new();
        let input = [1, 2, 3, 4, 5, 6, 7, 8];

        let mut expected = [0; 2];
        assert_eq!(reference.process_block(&input, &mut expected), 2);

        for &x in &input[..4] {
            let _ = by_block.process_sample(x);
        }
        let mut actual = [0; 1];
        assert_eq!(by_block.process_block(&input[4..], &mut actual), 1);
        assert_eq!(actual[0], expected[1]);
    }

    #[test]
    fn empty_block_is_noop() {
        let mut filter = CicDecimationFilter::<4, 2>::new();
        let empty_in: [i32; 0] = [];
        let mut empty_out: [i32; 0] = [];
        assert_eq!(filter.process_block(&empty_in, &mut empty_out), 0);

        assert_eq!(filter.process_sample(2), None);
        assert_eq!(filter.process_sample(2), None);
        assert_eq!(filter.process_sample(2), None);
        assert_eq!(filter.process_sample(2), Some(20));
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "process_block requires a frame boundary")]
    fn process_block_requires_frame_boundary() {
        let mut filter = CicDecimationFilter::<4, 2>::new();
        let _ = filter.process_sample(1);
        let mut output = [0; 1];
        let _ = filter.process_block(&[0; 4], &mut output);
    }

    #[test]
    fn overflow_test() {
        let mut filter = CicDecimationFilter::<4, 2>::new();

        for _ in 0..1000 {
            let _ = filter.process_sample(i32::MAX);
        }
    }

    #[test]
    fn block_overflow_test() {
        let mut filter = CicDecimationFilter::<4, 2>::new();
        let input = [i32::MAX; 64];
        let mut output = [0; 16];
        assert_eq!(filter.process_block(&input, &mut output), 16);
    }

    // 出力範囲のテスト
    // CICフィルターはMが4, Nが2とする。
    // 最大出力はM^N = 4^2 = 16倍される。
    // 入力範囲が-1~1の場合、出力範囲は-16~16
    #[test]
    fn output_range_test() {
        let mut filter = CicDecimationFilter::<4, 2>::new();

        for _ in 0..1000 {
            let _result = filter.process_sample(1);
        }

        for _ in 0..10 {
            if let Some(output) = filter.process_sample(1) {
                println!("{}", output);
                assert!(output == 16); //4^2
            }
        }

        for _ in 0..1000 {
            let _result = filter.process_sample(-1);
        }

        for _ in 0..10 {
            if let Some(output) = filter.process_sample(-1) {
                println!("{}", output);
                assert!(output == -16); //4^2
            }
        }
    }

    #[test]
    fn bit_growth_test() {
        let filter = CicDecimationFilter::<64, 3>::new();
        assert_eq!(filter.bit_growth(), 18);

        let filter = CicDecimationFilter::<32, 5>::new();
        assert_eq!(filter.bit_growth(), 25);

        let filter = CicDecimationFilter::<8, 5>::new();
        assert_eq!(filter.bit_growth(), 15);

        let filter = CicDecimationFilter::<3, 2>::new();
        assert_eq!(filter.bit_growth(), 4);

        let filter = CicDecimationFilter::<1, 1>::new();
        assert_eq!(filter.bit_growth(), 0);

        // 5^2 = 25 needs 5 bits; the formula reports the power-of-two upper bound.
        let filter = CicDecimationFilter::<5, 2>::new();
        assert_eq!(filter.bit_growth(), 6);
    }

    #[test]
    fn matches_v0_5_1_golden_vector() {
        let mut state = 0x1234_5678u32;
        let input: Vec<i32> = (0..64 * 8)
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                if state & 0x8000_0000 != 0 {
                    1
                } else {
                    -1
                }
            })
            .collect();
        let expected = [
            212344, -2011878, -19688846, -15818466, 9868782, 19561284, -128362378, -185532206,
        ];

        let mut filter = CicDecimationFilter::<64, 5>::new();
        let mut output = [0; 8];
        assert_eq!(filter.process_block(&input, &mut output), 8);
        assert_eq!(output, expected);

        let mut filter = CicDecimationFilter::<64, 5>::new();
        let mut actual = Vec::new();
        for &x in &input {
            if let Some(y) = filter.process_sample(x) {
                actual.push(y);
            }
        }
        assert_eq!(actual, expected);
    }

    #[test]
    fn block_matches_sample_on_full_range_input() {
        fn check<const M: usize, const N: usize>() {
            let specials = [
                i32::MIN,
                i32::MAX,
                0,
                1,
                -1,
                i32::MIN + 1,
                i32::MAX - 1,
                123_456_789,
                -987_654_321,
                42,
            ];
            let mut state = 0x9e37_79b9u32;
            let input: Vec<i32> = (0..M * 32)
                .map(|i| {
                    if i < specials.len() {
                        specials[i]
                    } else {
                        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                        state as i32
                    }
                })
                .collect();

            let mut by_sample = CicDecimationFilter::<M, N>::new();
            let mut expected = Vec::new();
            for &x in &input {
                if let Some(y) = by_sample.process_sample(x) {
                    expected.push(y);
                }
            }

            let mut by_block = CicDecimationFilter::<M, N>::new();
            let mut actual = vec![0; input.len() / M];
            assert_eq!(by_block.process_block(&input, &mut actual), actual.len());
            assert_eq!(actual, expected);
        }

        check::<3, 2>();
        check::<7, 3>();
        check::<64, 5>();
    }
}
