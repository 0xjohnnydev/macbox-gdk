# Native Metal correctness and performance benchmarks

Use the synthetic Metal suite to check that an optimization preserves output.
Then measure the change on the same machine and workload as the baseline.

## Start with GPU-produced indirect work

The existing tests check clamped indirect compute and draw separately using
CPU-initialized arguments in [the Metal fixtures](../crates/gdk-gpu/src/metal/tests.rs).
Add a synthetic case using [`Stream`](../crates/gdk-gpu/src/metal/stream.rs).
Use `dispatch` to generate the records and count buffer, `indirect` to write
visibility, and `draw` to consume that visibility. Submit the full sequence
on one queue and read back after completion. This checks ordering while the
arguments and visibility stay resident on the GPU.

- Use small integer inputs and an integer target for an exact CPU reference.
  Initialize the buffers, target, and guard regions to recognizable sentinels.
- Include a zero count, a positive count, and a count that exceeds record
  capacity. Check the produced arguments, the full visibility buffer and
  target, and bytes beyond the written range. Run the same case after updating
  a compatible descriptor and after reusing the backing following retirement.
- Keep validation readback outside the timed interval. For performance,
  repeat the verified sequence with a controlled mix of empty and nonempty
  inputs. Record CPU recording and submission time, GPU time, time spent
  waiting for completion, and CPU-to-GPU and GPU-to-CPU bytes per iteration.

## Benchmark resource-management changes separately

### Prepare a bounded descriptor set during recording

Use the existing slot-key check in the [Metal descriptor heap](../crates/gdk-gpu/src/descriptor/metal.rs).
For commands whose complete descriptor set can be proven, deduplicate the
referenced slots during recording and retain their keys. Recheck those keys
at submission and pass changed slots to `sync_indices`. Use `sync_ranges`
for draws with unresolved GPU-selected descriptors. Test sparse edits, dense
edits, view replacement, and backing remaps at the same address. Compare
full output, slots examined and mirrored, and recording and submit time.

### Retain and revalidate resolved shared ranges

In [stream resolution](../crates/gdk-gpu/src/metal/stream.rs), measure reuse
of a resolved constant or argument range between submissions of the same
stream. Build on the wrapping stamps and invalidation already used by
[`WrapCacheGuard`](../crates/gdk-gpu/src/metal/memory.rs). Require a matching
backing, covered range, and live mapping generation under the mapping guard.
Retain the backing until the queue retires its last use. Resolve again on a
miss or remap. A synthetic ring should exercise partial writes, reuse after
retirement, GPU-written overlaps, and submission on two queues. Compare the
bytes consumed by shaders, address lookups, staging bytes, and waits.

### Compare queue-scoped staging with the global upload pool

Start with [`StagingChunk` and `StagingBatch`](../crates/gdk-gpu/src/metal/texture.rs).
Measure borrowing one bounded staging allocation for small linear mip uploads
and returning it on retirement through the existing
[queue-owned staging lifetime](../crates/gdk-gpu/src/metal/queue.rs).
Compare the current global pool with queue-scoped reuse under one-mip and
full-chain updates. Include two queues, overlapping retirements, and uploads
above the cap. Match every mip and guard byte and report allocation count,
transfer bytes, and peak retained staging memory.

## Report the baseline and candidate together

- Record the machine and memory size, software revisions, queue count,
  texture formats and dimensions, cache state, warm-up, sample count, and
  validation settings. Pin the Metal Shader Converter version and
  instrumentation, compute encoder mode (`MACBOX_METAL_SERIAL_COMPUTE`),
  and any upscaler settings. Change one variable per comparison. Repeat
  baseline and candidate runs in alternating order.
- Use `MACBOX_METAL_STATS=1` for phase counters and `=2` for a separate GPU
  timing run. Record peak process and GPU memory and swap. Keep instrumentation
  settings equal on both sides. Compute p50, p95, and p99 from individual
  samples because the periodic summaries aggregate multiple frames.
- For a displayed workload, record the source and drawable dimensions and
  distinguish newly completed GPU frames from repeated presents. Require
  matching output checks before comparing cadence. Use completion and
  display timestamps when available. Report missing display timestamps
  explicitly. Keep cold compilation, warm startup, and steady-state work
  in separate intervals.
