# Render acceptance (track A3)

The criterion: a 3840 x 2160 render at 512 samples finishes in under 3 minutes on an M3 Pro.

## What was measured

The measurement was taken on this checkout's machine, an Apple M5 Max. It was not taken on an
M3 Pro. The M3 Pro run is still open: Quentin runs the same command on an M3 Pro at the same
commit, or accepts another machine in its place. Until then this document does not claim
"under 3 minutes on M3 Pro".

| Field | Value |
| --- | --- |
| Machine | Apple M5 Max (18 CPU cores, 40 GPU cores, 48 GB) |
| OS | macOS 27.3 (26C5047e) |
| Commit | 6babf1f (bridge `render.rs` as committed in 8648fdf) |
| Scene | Benchmark scene: a box, a cylinder and a sphere (three bodies) |
| Size | 3840 x 2160 |
| Samples | 512, max depth default, ACES fitted, sky environment |
| Method | `gpu_path` (Metal path tracer) |
| Time | 295.26 s |
| PNG | 212 232 bytes |
| EXR (linear master) | 132 745 587 bytes |
| Against 180 s | Fail |

Command (run from the repository root):

```
cargo test -p viaform-ffi --release -- --ignored render_3840_by_2160_at_512_samples_finishes_under_three_minutes --nocapture
```

## Conditions

The machine was heavily loaded during the run. Several other agents were compiling Rust and
Swift in the same checkout, and the load average was between 180 and 260. The GPU was shared with
those builds and with simulator runs. The time above is therefore an upper bound for this machine,
not a clean figure. A rerun on an idle machine is needed before the number is read as the
renderer's speed.

## Not measured yet

- The same render in the Mac app (drone sample, Render workspace, 4K UHD, 512 samples, EXR on),
  read from the `seconds` field of the saved record in `index.json`. The app adds only polling, so
  it is expected within 10 % of the benchmark.
- The M3 Pro run named by the criterion.
- iPad: the GPU path tracer builds for iOS devices and the simulator, but the simulator has no
  Metal adapter for it (`HostUnavailable`), so iPad renders there fall back to the CPU preview,
  which is capped at 4096 per side and 4 194 304 pixels. A device run has not been made.
