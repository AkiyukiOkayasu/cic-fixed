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
//! let result = filter.process(0);
//! assert!(result.is_none());
//! let result = filter.process(1);
//! assert!(result.is_none());
//! let result = filter.process(2);
//! assert!(result.is_none());
//! let result = filter.process(3);
//! assert!(result.is_some());
//! assert_eq!(result.unwrap(), 10);
//! ```
//!
//! For PDM to PCM conversion, process whole decimation frames with
//! [`CicDecimationFilter::process_block`] instead of calling
//! [`CicDecimationFilter::process_sample`] for every bit.
//! It removes the per-sample decimation branch and keeps the integrator state in registers.
//!
#![cfg_attr(not(test), no_std)]

/// CIC decimation filter.  
/// - `M` - Decimation factor  
/// - `N` - Number of stages  
#[derive(Clone, Copy, Debug)]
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

    /// Process the input and return the output when the decimator is ready to output a value.     
    ///
    /// This is kept for compatibility. Prefer [`Self::process`] for new code.
    ///
    /// # Arguments
    ///
    /// * `input` - The input to filter.
    ///
    /// # Returns
    ///
    /// The output of the filter.
    ///
    /// The output range is Input range * (M^N). For example, if Input range is +/-1, M is 4, and N is 2, the output range is +/-16.
    /// When the decimator is ready to output a value, it will return `Some(output)`. Otherwise, it will return `None`.
    #[inline]
    #[must_use]
    pub fn process_sample(&mut self, input: &i32) -> Option<i32> {
        self.process(*input)
    }

    /// Process one input sample and return the output when the decimator is ready.
    ///
    /// # Arguments
    ///
    /// * `input` - The input to filter.
    ///
    /// # Returns
    ///
    /// `Some(output)` once every `M` input samples, otherwise `None`.
    #[inline]
    #[must_use]
    pub fn process(&mut self, input: i32) -> Option<i32> {
        let output = integrate(&mut self.integrators, input);

        self.countdown -= 1;
        if self.countdown == 0 {
            self.countdown = M;
            Some(differentiate(&mut self.differentiators, output))
        } else {
            None
        }
    }

    /// Process exactly `M` input samples and return one decimated output.
    ///
    /// This is the fastest path for block oriented processing such as a PDM to PCM conversion.
    /// The filter is left at a frame boundary, so a pending [`Self::process_sample`] phase is discarded.
    ///
    /// # Arguments
    ///
    /// * `input` - Exactly `M` input samples.
    ///
    /// # Returns
    ///
    /// The decimated output of the frame.
    #[inline]
    #[must_use]
    pub fn process_frame(&mut self, input: &[i32; M]) -> i32 {
        let output = integrate_frame(&mut self.integrators, input);
        self.countdown = M;
        differentiate(&mut self.differentiators, output)
    }

    /// Process whole decimation frames in `input` and write one output per frame to `output`.
    ///
    /// Input samples that do not fill a complete frame are ignored.
    /// Frames that do not fit in `output` are not consumed.
    /// The filter is left at a frame boundary, so a pending [`Self::process_sample`] phase is discarded.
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
        let mut written = 0;
        for (frame, out) in input.chunks_exact(M).zip(output.iter_mut()) {
            let frame: &[i32; M] = frame.try_into().expect("chunk size is M");
            let integrated = integrate_frame(&mut self.integrators, frame);
            *out = differentiate(&mut self.differentiators, integrated);
            written += 1;
        }
        self.countdown = M;
        written
    }

    /// Reset the internal state to the initial state.
    pub fn reset(&mut self) {
        *self = Self::new();
    }

    /// Returns the number of bits increased by passing through the CIC decimation filter.
    ///
    /// The bit increase by the CIC decimation filter can be expressed by the following equation.
    ///
    /// `ceil(log2(M)) * N`
    ///
    /// M is the decimation factor and N is the number of stages.
    /// This is an upper bound that is exact when M is a power of two.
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
        let result = filter.process_sample(&0);
        assert!(result.is_none());
        let result = filter.process_sample(&1);
        assert!(result.is_none());
        let result = filter.process_sample(&2);
        assert!(result.is_none());
        let result = filter.process_sample(&3);
        assert!(result.is_some());
        assert_eq!(result.unwrap(), 10);

        let result = filter.process_sample(&2);
        assert!(result.is_none());
        let result = filter.process_sample(&-1);
        assert!(result.is_none());
        let result = filter.process_sample(&-2);
        assert!(result.is_none());
        let result = filter.process_sample(&1);
        assert!(result.is_some());
        assert_eq!(result.unwrap(), 16);

        let result = filter.process_sample(&2);
        assert!(result.is_none());
        let result = filter.process_sample(&-1);
        assert!(result.is_none());
        let result = filter.process_sample(&-2);
        assert!(result.is_none());
        let result = filter.process_sample(&1);
        assert!(result.is_some());
        assert_eq!(result.unwrap(), 0);

        let result = filter.process_sample(&2);
        assert!(result.is_none());
        let result = filter.process_sample(&-1);
        assert!(result.is_none());
        let result = filter.process_sample(&-2);
        assert!(result.is_none());
        let result = filter.process_sample(&1);
        assert!(result.is_some());
        assert_eq!(result.unwrap(), 0);

        let result = filter.process_sample(&0);
        assert!(result.is_none());
        let result = filter.process_sample(&1);
        assert!(result.is_none());
        let result = filter.process_sample(&2);
        assert!(result.is_none());
        let result = filter.process_sample(&3);
        assert!(result.is_some());
        assert_eq!(result.unwrap(), 8);

        let result = filter.process_sample(&3);
        assert!(result.is_none());
        let result = filter.process_sample(&3);
        assert!(result.is_none());
        let result = filter.process_sample(&-2);
        assert!(result.is_none());
        let result = filter.process_sample(&1);
        assert!(result.is_some());
        assert_eq!(result.unwrap(), 32);
    }

    #[test]
    fn process_matches_process_sample() {
        let input = [0, 1, 2, 3, 2, -1, -2, 1, 2, -1, -2, 1, 0, 1, 2, 3];
        let mut by_sample = CicDecimationFilter::<4, 2>::new();
        let mut by_value = CicDecimationFilter::<4, 2>::new();
        for &x in &input {
            assert_eq!(by_sample.process_sample(&x), by_value.process(x));
        }
    }

    #[test]
    fn process_frame_matches_process_sample() {
        let input = [0, 1, 2, 3, 2, -1, -2, 1, 2, -1, -2, 1, 0, 1, 2, 3];
        let mut by_sample = CicDecimationFilter::<4, 2>::new();
        let mut by_frame = CicDecimationFilter::<4, 2>::new();

        let mut expected = [0; 4];
        let mut n = 0;
        for &x in &input {
            if let Some(y) = by_sample.process_sample(&x) {
                expected[n] = y;
                n += 1;
            }
        }

        let mut actual = [0; 4];
        for (i, chunk) in input.chunks_exact(4).enumerate() {
            actual[i] = by_frame.process_frame(chunk.try_into().unwrap());
        }

        assert_eq!(actual[..n], expected[..n]);
    }

    #[test]
    fn process_block_matches_process_sample() {
        let input: [i32; 32] = core::array::from_fn(|i| (i as i32 % 7) - 3);
        let mut by_sample = CicDecimationFilter::<4, 2>::new();
        let mut by_block = CicDecimationFilter::<4, 2>::new();

        let mut expected = [0; 8];
        let mut n = 0;
        for &x in &input {
            if let Some(y) = by_sample.process_sample(&x) {
                expected[n] = y;
                n += 1;
            }
        }

        let mut actual = [0; 8];
        let written = by_block.process_block(&input, &mut actual);
        assert_eq!(written, 8);
        assert_eq!(actual, expected);
    }

    fn assert_frame_paths_match<const M: usize, const N: usize>(input: &[i32]) {
        let mut by_sample = CicDecimationFilter::<M, N>::new();
        let mut expected = Vec::new();
        for &x in input {
            if let Some(y) = by_sample.process_sample(&x) {
                expected.push(y);
            }
        }

        let mut by_frame = CicDecimationFilter::<M, N>::new();
        let mut actual = Vec::new();
        for frame in input.chunks_exact(M) {
            actual.push(by_frame.process_frame(frame.try_into().unwrap()));
        }
        assert_eq!(actual, expected);

        let mut by_block = CicDecimationFilter::<M, N>::new();
        let mut block = vec![0; input.len() / M];
        let written = by_block.process_block(input, &mut block);
        assert_eq!(written, block.len());
        assert_eq!(block, expected);
    }

    #[test]
    fn frame_paths_handle_unroll_remainders() {
        let input: Vec<i32> = (0..63).map(|i| (i % 5) - 2).collect();
        assert_frame_paths_match::<1, 2>(&input[..21]);
        assert_frame_paths_match::<3, 2>(&input[..21]);
        assert_frame_paths_match::<7, 3>(&input);
        assert_frame_paths_match::<32, 3>(&input);
        let input: Vec<i32> = (0..64 * 3).map(|i| (i % 5) - 2).collect();
        assert_frame_paths_match::<64, 5>(&input);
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
    fn reset_test() {
        let mut filter = CicDecimationFilter::<4, 2>::new();
        for _ in 0..10 {
            let _ = filter.process(1);
        }
        filter.reset();
        assert_eq!(filter.process_frame(&[1; 4]), 10);
    }

    #[test]
    fn overflow_test() {
        let mut filter = CicDecimationFilter::<4, 2>::new();

        for _ in 0..1000 {
            let _ = filter.process_sample(&i32::MAX);
        }
    }

    // 出力範囲のテスト
    // CICフィルターはMが4, Nが2とする。
    // 最大出力はM^N = 4^2 = 16倍される。
    // 入力範囲が-1~1の場合、出力範囲は-16~16
    #[test]
    fn output_range_test() {
        let mut filter = CicDecimationFilter::<4, 2>::new();

        for _ in 0..1000 {
            let _result = filter.process_sample(&1);
        }

        for _ in 0..10 {
            if let Some(output) = filter.process_sample(&1) {
                println!("{}", output);
                assert!(output == 16); //4^2
            }
        }

        for _ in 0..1000 {
            let _result = filter.process_sample(&-1);
        }

        for _ in 0..10 {
            if let Some(output) = filter.process_sample(&-1) {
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
    }
}
