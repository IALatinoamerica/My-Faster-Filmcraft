# Updating this fork to a new FilmCraft release

This repository is Bruno's personal fork of the FilmCraft video editor. It is upstream FilmCraft
plus a focused set of custom changes: timeline playback and scrubbing optimizations, render
diagnostics, and fork safeguards. Every time FilmCraft publishes a release, this fork is updated
to it using the procedure below.

You need no other knowledge of the project to carry it out. Follow [AGENTS.md](AGENTS.md) for
coding rules; explicit instructions from Bruno for the task take precedence over this file.

## Owner's update policy

**Take everything from the release. Keep our custom changes working.**

- Merge the whole release. Do not selectively port commits or debate whether an update is "needed".
- Our custom changes stay, **even when FilmCraft adds its own optimization or implementation in
  the same area**. Where the two overlap, our version keeps doing the work it does today. Upstream's
  version is not adopted in its place because it is newer, and ours is not dropped because upstream
  now has something similar.
- Everything outside our custom changes stays upstream's, with no local edits. This keeps future
  updates small.
- An update is finished only when the verification in section 5 confirms playback and seek speed
  are intact **and** the result is installed on the system (section 7), so Bruno can open FilmCraft
  from his menu and work.

If keeping one of our custom changes is impossible without changing what it does (upstream removed
or redesigned the code it stands on), stop before making that change, explain what upstream changed
and what you propose, and wait for Bruno's answer. Never delete an optimization to finish a merge.

## What "update" authorizes

An instruction to update authorizes: fetching from upstream, merging the release tag into local
`main`, resolving conflicts, building, running checks and benchmarks, committing the merge locally,
and installing the result as the system's `filmcraft` package (section 7). Installation requires
Bruno's password; he enters it himself when asked.

It does **not** authorize: pushing anywhere, installing any other software or build tool, editing
Bruno's launcher files (section 7), modifying external test projects, or changing code for any
reason other than making the merge work.

## The repository

| Thing | Value |
|---|---|
| `origin` | Bruno's fork on GitHub. Never push unless he asks. |
| `upstream` | `https://github.com/storytold/filmcraft.git`, the official project. Never push to it. |
| Releases | Tags `vX.Y.Z` on upstream. They are cut from release branches, so a release tag is usually **not** an ancestor of upstream `main`. Merge the tag, not `main`. |
| Version shown by the app | `version` in the root `Cargo.toml`. It comes with the merge; never edit it by hand. |
| Where the code lives | This checkout. Installing copies the built binaries to the system. |
| How Bruno runs the fork | The system package `filmcraft` (`/usr/bin/filmcraft`, `/usr/bin/filmcraft-cli`), built from this checkout and installed in section 7. Its package version ends in `+fork.<commit>`. |
| Restore points | A tag `pre-<version>-merge` made before each update. |

The app shows an "update available" notice when the `version` it was built with is older than the
latest release. Upstream's notice has an "Update and Restart" button that installs the official
build over the installed package, which would overwrite the fork and lose our changes. This fork
shows its own notice instead, with that button greyed out. Updates are always performed here.

## What must survive: custom behavior by area

List fork commits at any time with `git log --oneline --no-merges upstream/release..main`.
Measured benchmark history lives in `plans/results.md`; `plans/` holds planned work not yet done.

### GPU effects and rendering (`crates/render`, `crates/gpu`)

| Behavior | What it must keep doing | Where it lives |
|---|---|---|
| Opacity masks on GPU | Media clips with an opacity mask render on the GPU instead of falling back to CPU. | `opacity_mask_op`, `MASK_PLANES` in `crates/render/src/plan.rs`; `FxOp::Mask` in `crates/render/src/gpufx.rs`; `OP_MASK` in `crates/gpu/src/fx.rs` and `fx.wgsl` |
| Per-effect masks on GPU | Effects limited by their own mask stay on the GPU on both media clips and adjustment layers. | `FxOp::Masked` in `crates/render/src/gpufx.rs`; `masked_op`, `mask_plane`, `has_masks` in `crates/render/src/plan.rs`; `masked_steps`, `Step::mask_begin` / `mask_mix`, `kept` in `crates/gpu/src/fx.rs` (reuses `OP_MIX_BASE`) |
| Transform with shutter angle on GPU | Transform with its own shutter angle stays on the GPU (unless it shrinks the frame). | `FxOp::ResampleBlur`, `transform_resample`, `SHUTTER_SAMPLES` in `gpufx.rs`; `OP_RESAMPLE_ACC` in `fx.rs` / `fx.wgsl`; `crates/render/src/vfx.rs` |
| Partial adjustment layers on GPU | An adjustment layer moved/scaled by Motion, not fully opaque, or with an opacity mask stays on the GPU. | `adjustment_weight` in `crates/render/src/lib.rs`; `adjustment_ops`, `adjustment_plane`, `ADJUSTMENT_PLANES` and the `Adjust` arm of `execute_cpu` in `plan.rs`; `FxOp::MixBase`, `mix_base` in `gpufx.rs`; `OP_MIX_BASE`, kept base texture (`mix_base`), binding 4 (`Step::table`) in `fx.rs` / `fx.wgsl` |
| Custom GPU effects (10 effects) | Luma Key, Rounded Crop, Drop Shadow, Noise (and legacy Noise), Ultra Key (op codes 102–109); Lens Distortion, Emboss, VR Digital Glitch monoscopic (op codes 111–113); VR Chromatic Aberrations monoscopic (op code 119); Color Key (op code 120). | `crates/render/src/gpufx_more.rs` (ours entirely); entries in `GPU_EFFECTS` and `FxOp::eval` in `gpufx.rs`; op codes and steps (`chroma_step`, `OP_CHROMA`, `OP_COLOR_KEY`, etc.) in `fx.rs` / `fx.wgsl`. VR Chromatic Aberrations uses custom trig/angle folding (`chroma`, `sample_wrap`, `small_sin_cos`, `sin_cos_turns` in `fx.wgsl`) because GPU built-ins are too imprecise near the top and bottom rows. |
| Full Color Grading on GPU | Looks, Color Wheels, Curves, Input LUT, Look LUT, HSL Secondary, and Sharpen run on the GPU (upstream runs only Basic, Creative sliders, and Vignette there). | `grade`, `GradeAdvanced`, `GradeLut`, `GradeHsl` in `gpufx_more.rs`; `FxOp::Seq` and the tail of the `"lumetri"` arm of `FxOp::eval` in `gpufx.rs`; `lut_step` and op codes 114–118 in `fx.rs` / `fx.wgsl`; `boxes_for_gauss`, `median_filter`, `blur_plane` made `pub(crate)` in `effects.rs` |
| Compact GPU upload for CPU-only clips | A media clip with a CPU-only effect is uploaded at its own size, not expanded to a full canvas. | `Unplaced`, `item_layer_unplaced` in `crates/render/src/lib.rs`; the CPU branch of `push_item` in `plan.rs` |
| Zero-copy VA-API DMA-BUF → Vulkan textures | On Linux, VA-API decoded 8-bit NV12 and 10-bit P010 frames stay in VRAM and bind directly as Vulkan textures instead of copying GPU → CPU → GPU. Exported DMA-BUF descriptors are cached per decoder surface and imported Vulkan textures are cached per `(session_id, surface_index)`. CPU effects, exports, thumbnails, and cropped frames keep `with_gpu_zero_copy(false)` and never receive cached DMA-BUF frames. | `crates/frame/src/dmabuf.rs` and `PixelData::Dmabuf` in `crates/frame/src/lib.rs` / `pool.rs`; `with_gpu_zero_copy` / `gpu_zero_copy` in `crates/media/src/cancel.rs`; `gpu_zero_copy` re-export in `crates/codecs/src/hw.rs`; `MAX_DMABUF_CACHED` and `dmabuf_ok` filtering in `crates/codecs/src/gop.rs`; `SurfaceLease`, `exported`, `read_dmabuf`, `is_leased` in `crates/platform/src/vaapi/va.rs`, `vaapi.rs`, `h264.rs`, `hevc.rs`; `crates/gpu/Cargo.toml` (`unsafe_code = "deny"` + Linux `vulkan`), `crates/gpu/src/dmabuf.rs` (`#[allow(unsafe_code)]`), `VULKAN_EXTERNAL_MEMORY_DMA_BUF`, `supports_dmabuf`, `dmabuf_cache`, `kind = 3` in `crates/gpu/src/lib.rs` and `composite.wgsl`; `crates/render/src/colorman.rs` and CPU-fallback guards in `plan.rs`; `set_dmabuf`, `PlanCache::MAX_DMABUF`, and `with_gpu_zero_copy` in `crates/ui-egui/src/frames.rs`, `app.rs`, `app/gpu.rs`, and `examples/bench/playback.rs` |
| Hardware bilinear sampling & GPU resource pooling | `composite.wgsl` uses hardware `textureSampleLevel` via a linear sampler (`@binding(6)` on `layer_bgl` / `blend_bgl`, gated on `FLOAT32_FILTERABLE` for `tex0`) instead of 4 manual `textureLoad`s per plane. `GpuCompositor` pools plane textures (`plane_pool`) and per-frame uniform buffers (`uniform_pool`); `FxStage` pools effect uniform buffers (`u_pool`). | `FLOAT32_FILTERABLE`, `linear_sampler`, `plane_pool`, `uniform_pool` in `crates/gpu/src/lib.rs`; `lin_samp` / `load4_clamped` / `load4_tex0` in `crates/gpu/src/composite.wgsl`; `u_pool` / `u_cursor` in `crates/gpu/src/fx.rs` |

**Intentional CPU fallbacks:** blend modes other than Normal on an adjustment layer, HDR sequences,
titles and nested sequences with effects, over/under and side-by-side VR layouts, Denoise windows
over 3 px, and effects with no GPU implementation (Twirl and any new upstream effects until ported).
`sequence.cpuReport` and the render bar identify them.

**Shader failure caveat:** any error in `crates/gpu/src/fx.wgsl` (even a reserved word used as an
identifier) causes the whole GPU effect stage to fail to start, silently falling back to CPU for
every effect with no on-screen error. The GPU tests in `crates/gpu` catch this (failing with
`"effect image"`).

### Media decoding and seeking (`crates/codecs`, `crates/platform`, `crates/render`, `crates/engine`, `crates/ui-egui`)

| Behavior | What it must keep doing | Where it lives |
|---|---|---|
| Parallel source prefetching | Media clips needed for one frame are decoded side by side instead of sequentially. | `prefetch_sources`, `media_requests` in `crates/render/src/plan.rs`; call in `crates/ui-egui/src/frames.rs` |
| Skip read-back of unshown frames | After a seek, the hardware decoder does not copy back frames earlier than the target frame, and scrubbing keeps a tight window (`SCRUB_KEEP_S = 0.05`) so non-reference frames earlier in the GOP are skipped. | `set_output_from` in `crates/codecs/src/video.rs`; `RETURN_BEFORE` (16) in `crates/codecs/src/gop.rs`; `SCRUB_KEEP_S` (0.05) in `crates/ui-egui/src/frames.rs`; `crates/platform/src/vaapi/{h264,hevc}.rs`, `vaapi.rs`, `hybrid.rs` |
| Fast VA-API slice header parsing & NV12/P010 readback | VA-API slice parsing unescapes only a 512-byte stack prefix for `SliceHeader::parse` (falling back to full `unescape_rbsp` only if needed) instead of heap-unescaping the entire compressed slice. CPU fallback readback copies uncropped luma in one slice and deinterleaves chroma in a single vectorized pass. | `handle_slice` in `crates/platform/src/vaapi/{h264,hevc}.rs`; `to_frame` in `crates/platform/src/biplanar.rs` |
| Larger decoder & frame cache pool | Keeps more live hardware decoders and cached frames across cuts and seeks (`MAX_LIVE_DECODERS = 16`, `HARD_DECODERS = 24`, `IDLE = 15 s`, `FRAME_BUDGET = 2 GiB`, `MAX_DMABUF_CACHED = 16`), and forward preroll sets `catch_up` so unshown frames before the playhead are skipped on startup. | `crates/codecs/src/gop.rs`; `schedule_playback` and `PlanCache::evict_behind` in `crates/ui-egui/src/frames.rs` |
| Separate decoders for duplicate on-screen files | A clip showing the same file at the same time as a lower-track or transition-overlapping clip, more than 0.5 s apart in the source, reads a separate decoder copy instead of thrashing one decoder. Clips at the same source moment still share one; exports get their own copies. | `crates/render/src/readers.rs` and `readers_tests.rs` (ours entirely); `reader_source` on `SourceProvider` and `readers::clip_source` in `media_frame` (`crates/render/src/lib.rs`); two `readers::clip_source` calls in `plan.rs` (`media_requests`, GPU branch of `push_item`); `reader_source`, `Readers`, `MAX_READERS`, `readers` field + `remove`/`clear` on `MediaPool`, `own_readers` and `reader_source` on `PoolProvider` (`crates/engine/src/media_pool.rs`); `reader_source` on `JobProvider` (`crates/ui-egui/src/frames.rs`). Tests: `crates/render/src/readers_tests.rs`, `crates/engine/src/readers_tests.rs`, `open_readers` in `media_pool.rs`, `crates/ui-egui/src/frames_readers_tests.rs` (with `mod` lines in `crates/engine/src/lib.rs` and `frames.rs`) |

### Timeline diagnostics and render bar (`crates/render`, `crates/engine`, `crates/ui-egui`)

| Behavior | What it must keep doing | Where it lives |
|---|---|---|
| CPU render report (`sequence.cpuReport`) | Lists, without decoding, the clips, adjustment layers, and transitions the GPU does not draw, with track, time, and reason. | `crates/render/src/slow_paths.rs` (ours entirely); `adjustment_fx`, `AdjustmentCpu`, `adjustment_cx`, `transition_cpu`, `note_device`, `noted_device` in `plan.rs`; `cpu_report_json` in `crates/engine/src/previews.rs` and its `query!` entry in `crates/engine/src/commands.rs`; `note_device` call in `crates/ui-egui/src/panels/monitor.rs`; `docs/control-protocol.md` |
| Planner-driven render bar | The red/yellow bar above the timeline (and `Render Effects In to Out`) reflects what this fork actually runs on GPU vs CPU, counts parallel media decodes once (as the slowest clip) instead of summing them, does not price title text/shape layers as effects, and shows red-stretch tooltips naming the clip and reason. | `gpu_fx_cost`, `gpu_layer_cost`, `cpu_layer_cost`, `layer_cost`, `estimate_cost`, `side_by_side_decode`, `GPU_EFFECT_MS`, `GPU_GRADE_MS`, and `graphic::is_layer` filter in `crates/render/src/preview.rs`; `is_full_grade` in `slow_paths.rs`; `crates/ui-egui/src/cpu_report.rs` and its call in `crates/ui-egui/src/panels/timeline/ruler.rs`; row at the end of `crates/ui-egui/src/i18n/es.tsv`; test `layers_decoded_side_by_side_count_the_slowest_decode_and_titles_no_effects` in `preview_tests.rs` |

### Fork safeguards, identity, and tooling (`crates/ui-egui`, `assets/`)

| Behavior | What it must keep doing | Where it lives |
|---|---|---|
| Non-installing update notice | A newer release opens our own notice with "Update and Restart" always greyed out; upstream's installing prompt must never open (**invariant:** no check may hand a found release to the library's `Updater`). Includes a "Don't show again for this version" checkbox persisted in `fork-skipped-update.txt` inside FilmCraft's data directory so startup checks stay quiet until a newer tag arrives (manual Help ▸ Check for Updates still shows it). | `fork_updater`, `fork_notice`, `Found`, `FORK_SKIPPED_FILE`, `read_skipped_version`, `write_skipped_version`, `fork_skip_checked`, `fork_skipped`, `fork_skipped_path`, `fork_manual_check`, and tests `a_found_release_shows_the_fork_notice_and_not_the_installing_prompt`, `skipped_version_round_trips_on_disk`, `ticking_skip_suppresses_same_version_on_restart_and_shows_newer_version` in `crates/ui-egui/src/updates_ui.rs`; four rows at the end of `crates/ui-egui/src/i18n/es.tsv` |
| Fork app icon | Gold owl icon so the fork is visually distinct from official FilmCraft. | `assets/app-icon/hicolor/*/apps/ai.storyteller.filmcraft.png` |
| Playback benchmark extensions | `--project`, `--sequence`, `--start`, and scenarios `project` and `project-seek`. | `crates/ui-egui/examples/bench/playback.rs` |

### Intentionally modified upstream tests

Our tests that compare GPU output with CPU or count work done are part of our changes—keep them and
update them if upstream changes signatures they call. In addition, five upstream tests were modified
on purpose because they asserted the old CPU-only behaviour; if upstream edits them, keep our
expectations:

- `transform_with_its_own_shutter_angle_runs_on_the_gpu_unless_it_shrinks` in `crates/render/src/gpufx.rs`
- `an_adjustment_layer_the_gpu_cant_run_plans_the_frame_on_the_cpu` in
  `crates/render/src/adjustment_tests.rs` (shutter case shrinks the frame; CPU-only effect is Twirl
  instead of Emboss; "opacity 50 %" and "Motion at 50 %" cases removed)
- `lumetri_unsupported_sections_fall_back` in `crates/gpu/src/fx_tests.rs` (only HDR and a Denoise
  window over 3 px fall back)
- `need_classification_none_yellow_red` in `crates/render/src/preview_tests.rs` and
  `enter_renders_the_red_segment_and_leaves_the_yellow_one` in
  `crates/engine/src/previews_tests.rs` (red clip uses four CPU-only effects; four GPU effects are
  yellow here)

---

## 1. Before touching anything

1. Run `git status`. If the working tree has uncommitted changes, stop and ask Bruno. Do not stash,
   reset, or commit his work.
2. Check that FilmCraft is not running (`pgrep -a -x filmcraft`). If it is, ask Bruno to save and
   close it; it may hold unsaved work, and it must be closed before installation. Never kill it.
3. Identify the target release. Use the version Bruno names. If he says "the latest", run
   `git fetch upstream --tags`, take the highest stable `vX.Y.Z` tag, and confirm on the official
   release page that it is a published release (not a draft or pre-release).
4. Check ancestry: `git merge-base --is-ancestor <last merged tag> <target tag>` must succeed. If it
   does not, the target is on another release line—report it and ask before merging.
5. Tag the restore point: `git tag pre-<version>-merge` (for example `pre-0.22.0-merge`).

**Disk space:** Disk space is tight. Build only into this checkout's `target/`. Do not set
`CARGO_TARGET_DIR`, create extra clones or worktrees, or leave temporary folders behind. If you run
any debug commands (`cargo check` or non-release tests) that populate `target/debug/`, run
`cargo clean --profile dev` from the repository root once done—it removes `target/debug/` while
keeping `target/release/` for packaging. Delete any temporary folders you created and report how
much space was freed.

## 2. Merge the release

```sh
git merge --no-edit vX.Y.Z
```

Always merge, never rebase: our commits keep their identity and future updates only face changes
since this tag.

Bruno may have GitHub Desktop open, which displays a "Resolve conflicts before Merge" dialog while a
merge is in progress. Tell him not to click "Continue merge" or "Abort merge"; the merge commit is
made here once checks pass.

## 3. Resolve conflicts and check silent collisions

Conflict rules:

- **Both sides added code** (e.g., tests at the end of a file or adjacent statements): keep both.
- **Upstream changed code we call or wrap:** keep our structure and apply upstream's change inside
  our version (do not replace our function with upstream's).
- **Upstream added a competing implementation of one of our features:** keep ours as the active path
  per the policy above, and remove any collision.
- **Files we never touched:** always take upstream's version.

After every merge—conflict or not—check these silent collisions by hand, because Git will not flag
them:

- **Op code numbers:** Each GPU op number must match between `crates/gpu/src/fx.rs` and
  `crates/gpu/src/fx.wgsl` and be unique in both. Ours occupy **100–120**. If upstream reaches that
  range, renumber ours in both files.
- **`GPU_EFFECTS` and `FxOp::eval` (`crates/render/src/gpufx.rs`):** Each effect name must appear
  once. If upstream added one of our effects, remove upstream's entry/arm so ours runs, and note it
  in the report.
- **Struct fields:** Upstream may add fields to structs we construct by hand (most often
  `effects::FxCtx`). Copy the field value from the surrounding context as upstream does nearby.
- **`VideoDecoder` (`crates/codecs/src/video.rs`):** `set_output_from` has a default no-op body. A
  new upstream decoder needs nothing, but a new upstream *wrapper* around a decoder must forward
  `set_output_from` (as `hybrid.rs` does), or seek performance regresses silently.
- **`SourceProvider` (`crates/render/src/lib.rs`):** `reader_source` defaults to the shared source.
  Any new upstream provider that *wraps* another (as `JobProvider` wraps `PoolProvider`) must
  forward `reader_source`, and any new video-frame lookup in `crates/render` that calls
  `sources.source(item.item)` must call `readers::clip_source` instead (audio and frame-rate lookups
  keep `source`).
- **`estimate_cost` (`crates/render/src/preview.rs`):** If upstream adds a new layer cost that
  includes media decoding, ensure `side_by_side_decode` still accounts for it so stacked clips do
  not falsely turn the render bar red.
- **Update notice (`crates/ui-egui/src/updates_ui.rs`):** If upstream reworks update checking,
  confirm no path passes a found release to the library's `Updater`.
- **`PixelData::Dmabuf` & CPU fallback guards:** Any new exhaustive `match` on `PixelData` must
  handle `PixelData::Dmabuf(_)`, and any new CPU-rendered fallback path in `crates/render/src/plan.rs`
  must run inside `with_gpu_zero_copy(false, || ...)` so CPU code never receives a DMA-BUF frame.
- **`layer_bgl` / `blend_bgl` sampler binding:** Any new bind group created for `layer_bgl` or
  `blend_bgl` in `crates/gpu/src/lib.rs` must include binding 6 (`&self.linear_sampler`).
- **`Accel::is_leased`:** Any new surface allocation loop in `crates/platform/src/vaapi/{h264,hevc}.rs`
  must skip surfaces where `self.accel.is_leased(i)` is true.

Do not use `unwrap`, `expect`, `panic!`, or `unsafe` in conflict resolutions (see `AGENTS.md` rule
13).

## 4. Build and check

Run from the repository root, in release mode, into `target/`. Leave `CRAFT_FONTS_DIR` unset (uses
bundled and system fonts) unless Bruno explicitly asks for extra fonts.

```sh
cargo fmt --all -- --check
cargo build --release -p filmcraft -p filmcraft-cli
cargo build --release -p filmcraft-ui-egui --example bench_playback
cargo test --release -p filmcraft-render -p filmcraft-gpu -p filmcraft-codecs -p filmcraft-platform
cargo test --release -p filmcraft-ui-egui --lib
cargo test --release -p filmcraft-engine --lib
cargo clippy --release -p filmcraft-render -p filmcraft-gpu -p filmcraft-codecs -p filmcraft-platform -p filmcraft-engine -p filmcraft-ui-egui --all-targets -- -D warnings
```

The test build compiles helpers the app build does not, so a second round of `missing field` errors
in tests is normal; fix them the same way.

**Known unrelated test failure:** In `filmcraft-engine`,
`export_tests::every_builtin_preset_exports_and_ffprobe_confirms` fails at `"APV 422-10"` because
the system `ffprobe` cannot read that codec. If it is the only failure and fails at that preset,
note it in the report and continue. Any other failure must be investigated.

Every other test must pass:
- A failure in our areas means the merge broke a custom path or upstream changed the reference
  output—determine which before changing any test. Never loosen a tolerance to make a test pass.
- A failure in an untouched area should be checked against a clean checkout of the release tag
  before setting it aside, and reported.

The full repository gate (`cargo xtask ci`) is optional; run it only if Bruno asks, and always
report which checks ran.

## 5. Verify speed and custom paths

Close other heavy programs before benchmarking and do not compile while benchmarks run.

External test projects live in `/media/bruno/SSD 500 2 Linux/Software/Exporter test project/`.
**Never save or modify them.** Run CLI inspection commands (`media.status`, `sequence.renderBar`,
`sequence.cpuReport`) on copies in your scratch folder.

### Step A: Confirm media is online (required before benchmarking a project)

Missing media renders as placeholder cards that play at full speed and produce meaningless
benchmarks. Define this helper from the repository root and run it on a scratch copy of each
project you benchmark:

```sh
check() {  # check <project copy> <sequence name>
python3 - "$1" "$2" "$(target/release/filmcraft-cli --project "$1" exec media.status)" <<'EOF'
import json, sys
proj, name, status = sys.argv[1], sys.argv[2], json.loads(sys.argv[3])
items = json.load(open(proj))["project"]["items"]
seqs = [k for k, v in items.items() if v["name"] == name and "Sequence" in v["kind"]]
if not seqs: sys.exit(f"no sequence named {name!r}")
used, todo = set(), list(seqs)
while todo:
    k = todo.pop()
    if k in used: continue
    used.add(k)
    kind = items.get(k, {}).get("kind", {})
    if "Subclip" in kind: todo.append(str(kind["Subclip"]["parent"]))
    if "Sequence" in kind:
        for tr in kind["Sequence"]["video_tracks"]:
            todo += [str(c["item"]) for c in tr["items"]]
bad = [m for m in status if str(m["item"]) in used and m["status"] != "online"]
for m in bad: print(m["status"], m["path"])
sys.exit(1 if bad else 0)
EOF
}
```

If `check` prints any offline file, stop—do not benchmark that project, do not edit it to point
elsewhere, and tell Bruno which project and files are missing.

### Step B: Routine verification set (every update)

Run this small representative set (one short playback check + one seek check) on every routine
update:

```sh
DIR="/media/bruno/SSD 500 2 Linux/Software/Exporter test project"
B=target/release/examples/bench_playback

# 1. Short playback check: zero-copy DMA-BUF, GPU opacity mask, HW bilinear sampling, HW decode
P="$DIR/FULL TEST.fcproj"
S="EDIT_PR_277 News Nov 02"
"$B" --hw auto --scenario project --project "$P" --sequence "$S" --start 0 --seconds 10 --res full

# 2. Longer check: random seeks across the timeline (or FULL TEST 02 start 140 for adjustment layers)
"$B" --hw auto --scenario project-seek --project "$P" --sequence "$S"
```

Check `shown` (out of 600 due), `cpu ms/f`, `ui p50`, `lat50` / `lat95`, and `hardware decoding:`:

| Project & run | What it checks | Healthy range | Regressed (CPU / slow path) |
|---|---|---|---|
| `FULL TEST`, play start 0 | Zero-copy DMA-BUF + GPU opacity mask + HW bilinear | ~570–600 shown, `cpu ms/f` ~2.0 ms, `ui p50` ~1.9 ms | handful of frames (0–5) or `cpu ms/f` ~8+ ms |
| `FULL TEST`, `project-seek` | Parallel prefetch, skip read-back & B-frame skip | `cpu ms/f` ~45–55 ms, `lat50` ~200–300 ms (idle) | `cpu ms/f` ~110+ ms or `lat50` ~600 ms |
| `FULL TEST`, `hardware decoding:` | Hardware decoding active | `0 declined, 0 fallbacks` | any declines/fallbacks |

Minor variance (a few frames or a few tens of milliseconds under load) is normal. A play run that
drops to a handful of frames means its GPU path regressed to CPU; `cpu ms/f` jumping back near
8 ms on `FULL TEST` means zero-copy DMA-BUF fell back to CPU readback. Fix regressions before
committing. If upstream is faster than before, keep our paths and mention it in the report.

### Step C: Targeted checks (only when the merge touched that area)

Run the matching check only if the release merge touched files in that area:

- **GPU effects (`gpufx.rs`, `gpufx_more.rs`, `fx.rs`, `fx.wgsl`):** Run the affected effect
  fixture(s) from the optional table below.
- **Masked effects (`FxOp::Masked`, `masked_op`, `masked_steps`):** Run `FX Color Grading Masked
  CAM.fcproj` (start 140) and `FX Color Grading Masked ADJ.fcproj` (start 140).
- **Duplicate-file readers (`readers.rs`, `SourceProvider`, `media_pool.rs`) or render bar
  (`preview.rs`):** Run `285 Gemini 4 NEON - Segundo corte.fcproj` (`04 Segundo corte`,
  `--start 90 --seconds 4`, expecting ~200 of 240 vs ~5 without) and confirm
  `target/release/filmcraft-cli --project "<scratch copy>" exec sequence.renderBar` has no
  `"state": "red"` segment.
- **CPU report (`slow_paths.rs`, `previews.rs`):** Run `sequence.cpuReport` on a scratch copy of a
  fully GPU-covered project (such as `S0201 HITPAW.fcproj`) and confirm it lists nothing.

### Optional / niche fixtures

Only needed for targeted checks or deeper investigation. Note that media for `285 Gemini 4 NEON` and
`S0201 HITPAW` lives in `Obs Recordings TEMPORARY` and may be cleared over time—always run `check`
first.

| Project file | Sequence name | Command / window | Expected healthy result |
|---|---|---|---|
| `FX <effect> CAM.fcproj` / `FX <effect> ADJ.fcproj` | `EDIT_PR_277 News Nov 02` | `--start 0 --seconds 10` | ~560–585 of 600 (vs 0–4 on CPU) |
| `FX Twirl CAM.fcproj` / `FX Twirl ADJ.fcproj` | `EDIT_PR_277 News Nov 02` | `--start 0 --seconds 10` | Near 0 (CPU-only control) |
| `FULL TEST 02.fcproj` | `EDIT_PR_282 News Nov 02` | `--start 380 --seconds 10` (Emboss + VR Digital Glitch) | ~560–580 of 600 |
| `FX Color Grading CAM.fcproj` / `ADJ.fcproj` | `EDIT_PR_282 News Nov 02` | `--start 140 --seconds 10` (all grading sections) | ~550–575 of 600 |
| `FX Color Grading Masked CAM.fcproj` / `ADJ.fcproj` | `EDIT_PR_282 News Nov 02` | CAM: starts `30`, `140`; ADJ: start `140` (`--seconds 10`) | ~550–585 of 600 (vs 0 on CPU) |
| `285 Gemini 4 NEON - Segundo corte.fcproj` | `04 Segundo corte` | `--start 90 --seconds 4` (same file on V1 & V2, 54 s apart); optional `86`, `80`, `96`, `300` (`--seconds 10`) | ~200 of 240 at 90 (vs 5); ~560–590 of 600 on 10 s windows; 0 red segments in `sequence.renderBar` |
| `S0201 HITPAW.fcproj` | `EDIT_PR_S0201 HITPAW` | Starts `5`, `30`, `50` (`--seconds 10`, VR Chromatic Aberrations adj layer) | ~505–555 of 600 (vs 0 on CPU); 0 red segments in `sequence.renderBar`; empty `sequence.cpuReport` |
| `S0201 HITPAW copy 02.fcproj` | `EDIT_PR_S0201 HITPAW` | `--start 20.8 --seconds 3` (Color Key) | ~130+ of 180 (vs ~16 on CPU); empty `sequence.cpuReport` |

## 6. Commit

1. Run `git add -A`, verify `git status` shows no unmerged files, and verify
   `grep -rn "<<<<<<<\|>>>>>>>" crates apps` finds nothing.
2. Create one merge commit naming the release and summarizing how each conflict was resolved. Do not
   push.
3. Confirm `target/release/filmcraft --version` prints the new version.

Wait until installation (section 7) is finished before giving Bruno the final report (section 8).

## 7. Install

Install only a committed merge that passed sections 4 and 5. This replaces the system `filmcraft`
package with one built from this checkout.

**1. Build the install tree** (locked dependencies, natural voices included; leave `CRAFT_FONTS_DIR`
unset unless asked):

```sh
packaging/linux/package.sh --formats tar
rm -rf dist/release
```

This leaves the install tree in `target/linux-package/root/`. Do not use `--formats deb`: it
requires `nfpm`, which is not installed here and must not be installed.

**2. Build the `.deb` package** from that tree (run as one block from the repository root):

```sh
set -e
V=$(awk -F'"' '/^\[workspace.package\]/{p=1} p&&/^version/{print $2; exit}' Cargo.toml)
PV="$V-1+fork.$(git rev-parse --short=8 HEAD)"
W=target/linux-package
rm -rf "$W/deb"; cp -R "$W/root" "$W/deb"; mkdir -m755 "$W/deb/DEBIAN"; chmod 755 "$W/deb/DEBIAN"
cat > "$W/deb/DEBIAN/control" <<EOF
Package: filmcraft
Version: $PV
Architecture: amd64
Maintainer: Bruno (personal fork)
Section: video
Priority: optional
Installed-Size: $(du -sk "$W/deb/usr" | cut -f1)
Depends: libc6 (>= 2.35), libgcc-s1, libxkbcommon0, libvulkan1 | libegl1, libasound2 | libasound2t64
Description: FilmCraft video editor, personal fork with faster timeline playback.
 Built from this checkout; replaces the official filmcraft package.
EOF
install -m755 packaging/linux/postinst.sh "$W/deb/DEBIAN/postinst"
install -m755 packaging/linux/postinst.sh "$W/deb/DEBIAN/postrm"
mkdir -p dist/fork
dpkg-deb --build --root-owner-group "$W/deb" "dist/fork/filmcraft-$PV.deb"
rm -rf "$W/deb"
```

Because the package is named `filmcraft`, installing it replaces the previous `filmcraft` package
directly—nothing needs to be uninstalled first. `dist/` is gitignored.

**3. Install it.** Confirm FilmCraft is closed (`pgrep -a -x filmcraft` prints nothing):

```sh
sudo dpkg -i "dist/fork/filmcraft-$PV.deb"
```

If you cannot show Bruno a password prompt, use your environment's secure secret prompt if it has
one; otherwise give him that exact command (with the filename expanded) to run himself. Never ask
for the password in chat and never store it.

**4. Verify the installation:**

```sh
dpkg -s filmcraft | grep '^Version'      # ends in +fork.<merge commit>
/usr/bin/filmcraft --version              # new release number
/usr/bin/filmcraft-cli --version
sha256sum /usr/bin/filmcraft target/linux-package/root/usr/bin/filmcraft   # identical hashes
```

**5. Keep one rollback package.** In `dist/fork/`, keep the package just installed and the one
immediately before it; delete older ones.

**Things to leave alone:**
- **Bruno's launcher:** `~/.local/share/applications/ai.storyteller.filmcraft.desktop` and
  `~/.local/bin/filmcraft` launch `/usr/bin/filmcraft` through his own wrapper script. Do not edit
  them.
- **Settings and presets:** `~/.local/share/filmcraft/`.
- **`.mcp.json`** in this repository, which points at `target/release/filmcraft-cli`.

## 8. Report and rollback

Report to Bruno:
- Release merged
- Conflicts and how each was resolved
- Any upstream feature/optimization set aside in favour of ours
- Checks that ran and checks that did not
- Benchmark results compared against section 5
- Installed package version
- Sizes of `target/` and `dist/` (and disk space freed if cleanup ran)

Launch FilmCraft only if Bruno asks.

**To undo an unpushed update** (only when Bruno asks):
1. Reinstall the previous package: `sudo dpkg -i dist/fork/<previous>.deb`
2. Discard the merge: `git reset --hard pre-<version>-merge`
