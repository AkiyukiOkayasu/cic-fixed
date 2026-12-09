//! Benchmarks for the CIC filter.
//!
//! The block benchmarks model PDM to PCM use: a long run of +/-1 samples is
//! filtered once per iteration, and only the decimated outputs are kept.
//!
//! # Example
//!
//! ```
//! cargo criterion
//! ```

use cic_fixed::CicDecimationFilter;
use criterion::{black_box, criterion_group, criterion_main, Criterion, Throughput};

/// Number of input samples per benchmark iteration.
const SAMPLES: usize = 64 * 1024;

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

fn cic_decimation_benchmark(c: &mut Criterion) {
    let mut filter = CicDecimationFilter::<64, 5>::new();
    c.bench_function("cic", |b| {
        b.iter(|| {
            if let Some(_x) = filter.process_sample(black_box(&1)) {
                // do nothing
            }
            if let Some(_x) = filter.process_sample(black_box(&-1)) {
                // do nothing
            }
        })
    });
}

fn block_benchmark<const M: usize, const N: usize>(c: &mut Criterion, name: &str) {
    let input = pdm_input();
    let mut output = vec![0i32; input.len() / M];
    let mut group = c.benchmark_group(name);
    group.throughput(Throughput::Elements(input.len() as u64));

    group.bench_function("process_sample", |b| {
        b.iter(|| {
            let mut filter = CicDecimationFilter::<M, N>::new();
            let mut n = 0;
            for &x in black_box(&input) {
                if let Some(y) = filter.process_sample(&x) {
                    output[n] = y;
                    n += 1;
                }
            }
            black_box(n);
            black_box(&output);
        });
    });

    group.bench_function("process", |b| {
        b.iter(|| {
            let mut filter = CicDecimationFilter::<M, N>::new();
            let mut n = 0;
            for &x in black_box(&input) {
                if let Some(y) = filter.process(x) {
                    output[n] = y;
                    n += 1;
                }
            }
            black_box(n);
            black_box(&output);
        });
    });

    group.bench_function("process_frame", |b| {
        b.iter(|| {
            let mut filter = CicDecimationFilter::<M, N>::new();
            let mut n = 0;
            for frame in black_box(&input).chunks_exact(M) {
                output[n] = filter.process_frame(frame.try_into().unwrap());
                n += 1;
            }
            black_box(n);
            black_box(&output);
        });
    });

    group.bench_function("process_block", |b| {
        b.iter(|| {
            let mut filter = CicDecimationFilter::<M, N>::new();
            let n = filter.process_block(black_box(&input), black_box(&mut output));
            black_box(n);
            black_box(&output);
        });
    });
}

fn block_benchmarks(c: &mut Criterion) {
    // Typical PDM microphone configuration: 3.072 MHz PDM, 48 kHz PCM.
    block_benchmark::<64, 5>(c, "block_m64_n5");
    // Lower order configuration for comparison.
    block_benchmark::<32, 3>(c, "block_m32_n3");
}

criterion_group!(benches, cic_decimation_benchmark, block_benchmarks);
criterion_main!(benches);
