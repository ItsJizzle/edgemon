# Changed copies of libraries

## softbuffer 0.4.8 (MIT or Apache-2.0, licences alongside)

Puts the drawn strip on the screen. Changed in `softbuffer/src/backends/cg.rs`
(macOS) only, in the places marked `EdgeMon` and the fields they use.

**Why:** the original hands out a blank page every frame and says so, and so
the whole strip was painted again for every graph frame. This copy keeps the
last frame and reports it, and only what moved is painted. One CPU graph went
from 0.87 % to 0.40 % of an M5 Air (made-up readings, 2026-12-14).

`Cargo.toml` also leaves out the benchmark, which is not copied.

**To update:** `iced` decides the version. Copy the new release here, make the
same change (or drop the copy, if the release keeps the frame itself) and
measure with a graph on.
