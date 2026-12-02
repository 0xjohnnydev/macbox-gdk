# Native Metal correctness and performance benchmarks

Use the synthetic Metal suite to check that an optimization preserves output.
Then measure the change on the same machine and workload as the baseline.

## Start with GPU-produced indirect work

The existing tests check clamped indirect compute and draw separately using
CPU-initialized arguments. Add a synthetic case in which a compute shader
writes the argument records and count buffer, an indirect compute dispatch
writes a visibility buffer, and a draw consumes that buffer. Submit the full
sequence on one queue and read back only after completion. This exercises the
ordering that allows GPU-written data to stay resident between passes.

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

| Candidate | Synthetic workload | What to check |
| --- | --- | --- |
| Prepare and publish a small set of referenced descriptor slots | Keep a large heap resident and change a sparse set of slots per frame. Run a second case with dense edits and a third with a remap at the same address. Measure against existing MacBox descriptor synchronization with published state and preparation settings recorded. | Match the entire output across generations. Include bindings with indices selected on the GPU. Use ordinary synchronization when the complete set of referenced views cannot be established. Count slots examined and published, recording time, and submission time. |
| Bind a proven shared buffer range directly | Reuse CPU-written constant and argument blocks on a ring. Compare MacBox’s current shared-backing and segment-resolution path with reusing a resolved view across submissions. Include partial writes, remaps at the same address, GPU-written overlaps, and reuse on another queue. | Verify the view against backing identity, range, mapping generation, and fence retirement on reuse. Match the bytes consumed by the GPU. Count resolution lookups, CPU copy bytes, staging allocations, and waits. |
| Reuse bounded staging for linear mip uploads | Repeatedly upload the same small set of textures with a mix of one-mip updates and full-chain updates. Compare existing pooled staging, a fresh-allocation control, and queue-scoped reuse with a byte cap. Include two queues and an allocation above the cap. | Match every mip and guard byte. Verify that staging ranges stay live through GPU retirement. Count allocations, uploaded bytes, and peak retained staging bytes. |

Bismarck's isolated controls motivate these candidates. They check complete
producer and consumer outputs and retain published view identities through
submission. In its linear upload control, the allocation count dropped from
16 to 1 against a fresh-allocation baseline while texel and guard bytes
matched. MacBox already pools uploads and batches descriptor synchronization.
Use its current implementation as the baseline before attributing any gain
from queue-scoped reuse, shared-range reuse, or narrower publication.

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
