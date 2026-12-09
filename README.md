# cic-fixed

[![Cargo](https://img.shields.io/crates/v/cic-fixed.svg)](https://crates.io/crates/cic-fixed)
[![Documentation](https://docs.rs/cic-fixed/badge.svg)](https://docs.rs/cic-fixed)

A CIC filter implementation for fixed point numbers.  
Implemented for use in converting PDM to PCM.  

## WIP

- [x] CIC decimation filter
- [ ] CIC interpolation filter

## no_std

cic-fixed works with no_std by default.
No setup is needed.  

## MSRV

Rust 1.88 or later.

## PDM to PCM

For PDM to PCM conversion, pass whole decimation frames to `process_block`.
The block path removes the per-sample decimation branch and keeps the integrator state in registers,
which roughly halves the Cortex-M0+ instructions per input sample for M=64, N=5
compared with calling `process_sample` for every bit.

Input samples are `i32`. Convert each PDM bit to -1 or 1 before filtering.
The output is scaled by M^N, so shift it to the target PCM word width.

```rust
use cic_fixed::CicDecimationFilter;

// 64:1 decimation, 5 stages.
let mut filter = CicDecimationFilter::<64, 5>::new();
let pdm = [1i32; 64 * 32];
let mut pcm = [0i32; 32];
let written = filter.process_block(&pdm, &mut pcm);
assert_eq!(written, pcm.len());
```

## Benchmark

`cargo bench` runs a dependency-free host throughput benchmark for `process_block` and `process_sample`.
Use it for relative comparisons; on Cortex-M0+, instruction count and on-target cycles are the metrics that matter.

## Upgrading from 0.5

`process_sample` takes the sample by value.

```rust
use cic_fixed::CicDecimationFilter;

let mut filter = CicDecimationFilter::<64, 5>::new();
let x = 1;

// 0.5: filter.process_sample(&x);
filter.process_sample(x); // 0.6
```
