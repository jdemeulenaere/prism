# desktop (delta of frame-measurement)

## MODIFIED Requirements

### Requirement: Window Frames in Frame Statistics
With frame statistics on, an app in a window MUST also report, after its `frame` line and the program thread's own lines, `frame stats: raster median <a> ms, p90 <b> ms, p99 <c> ms, max <d> ms (<k> frames presented)`, the main thread's time to rasterize and present each presented frame, and `frame stats: input to present ...`, the time from the program thread taking a frame's first event to the main thread presenting that frame.

#### Scenario: A window app's frame statistics
- **WHEN** the window smoke test runs with `PRISM_WINDOW_TESTS=1` and frame statistics on, and presents two different display lists after one input event each
- **THEN** the window's report lines read `raster` with `(2 frames presented)` and `input to present` with two samples
