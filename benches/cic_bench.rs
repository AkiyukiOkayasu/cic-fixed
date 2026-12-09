//! Dependency-free throughput benchmark.
//!
//! Run with `cargo bench`.
//! These are host measurements. The real target is Cortex-M0+, where instruction
//! count and memory access matter more than host throughput.
//!
//! The benchmark compares `process_block` with per-sample `process_sample` on a
//! long run of PDM-like +/-1 samples.

use std::hint::black_box;
use std::time::{Duration, Instant};

use cic_fixed::CicDecimationFilter;

/// Number of input samples per iteration.
const SAMPLES: usize = 64 * 1024;

/// Number of iterations per measurement. The best time is reported.
const ROUNDS: usize = 200;

fn pdm_input() -> Vec<i32> {
    let mut state = 0x1234_5678u32;
    (0..SAMPLES)
        .map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            if state & 0x8000_0000 != 0 {
                1
            } else {
                -1
            }
        })
        .collect()
}

fn bench_config<const M: usize, const N: usize>(name: &str) {
    let input = pdm_input();
    let mut output = vec![0i32; input.len() / M];

    let mut best_block = Duration::MAX;
    let mut best_sample = Duration::MAX;

    for _ in 0..ROUNDS {
        let mut filter = CicDecimationFilter::<M, N>::new();
        let start = Instant::now();
        let written = filter.process_block(black_box(&input), black_box(&mut output));
        let elapsed = start.elapsed();
        black_box(written);
        best_block = best_block.min(elapsed);

        let mut filter = CicDecimationFilter::<M, N>::new();
        let mut written = 0;
        let start = Instant::now();
        for &x in black_box(&input) {
            if let Some(y) = filter.process_sample(x) {
                output[written] = y;
                written += 1;
            }
        }
        let elapsed = start.elapsed();
        black_box(written);
        best_sample = best_sample.min(elapsed);
    }
    black_box(&output);

    let samples = input.len() as f64;
    println!(
        "{name:8} M={m:<3} N={n:<2} block={block:>8.3} ns/sample sample={sample:>8.3} ns/sample",
        m = M,
        n = N,
        block = best_block.as_nanos() as f64 / samples,
        sample = best_sample.as_nanos() as f64 / samples,
    );
}

fn main() {
    println!("best of {ROUNDS} rounds, {SAMPLES} samples per round");
    bench_config::<64, 5>("pdm48k");
    bench_config::<32, 3>("pdm32k");
    bench_config::<4, 2>("small");
}
