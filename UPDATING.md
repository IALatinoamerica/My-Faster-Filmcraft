# Updating this fork to a new FilmCraft release

This repository is Bruno's personal fork of the FilmCraft video editor. It is FilmCraft plus a
small set of changes that make timeline playback and scrubbing fast on his machine. Every time
FilmCraft publishes a release, the fork is updated to it. This file is the procedure.

You need no other knowledge of the project to carry it out. Follow [AGENTS.md](AGENTS.md) for
the coding rules; explicit instructions from Bruno for the task take precedence over this file.

## Owner's update policy

**Take everything from the release. Keep our optimizations working.**

- Unlike a selective port, the whole release is merged. There is no review of whether the update
  is "needed": it always is.
- Our optimizations stay, **even when FilmCraft has optimized the same area itself**. Where the
  two overlap, our version keeps doing the work it does today. Upstream's version is not adopted
  in its place because it is newer, and ours is not dropped because upstream now has something
  similar.
- Everything outside our optimizations is upstream's: take it as it comes, with no local changes.
  This keeps the next update small.
- An update is finished only when the benchmark in section 5 shows the speed is still there
  **and** the result is installed on the system (section 7), so that Bruno can open FilmCraft
  from his menu and work. A merge that compiles and passes tests but plays slowly has lost the
  work, and a merge that is not installed has not reached him.

If keeping one of our optimizations is impossible without changing what it does (upstream removed
or redesigned the code it stands on), stop before that change, explain what upstream changed and
what you propose, and wait for Bruno's answer. Do not delete an optimization to finish a merge.

## What "update" authorizes

An instruction to update authorizes: fetching from upstream, merging the release into local
`main`, resolving conflicts, building, running the checks, committing the merge locally, and
installing the result as the system's `filmcraft` package (section 7). The installation needs
Bruno's password; he types it himself when asked.

It does not authorize: pushing anywhere, installing any other software or build tool, editing
Bruno's launcher files (see section 7), or changing code for any reason other than making the
merge work.

## The repository

| Thing | Value |
|---|---|
| `origin` | Bruno's fork on GitHub. Never push unless he asks. |
| `upstream` | `https://github.com/storytold/filmcraft.git`, the official project. Never push to it. |
| Releases | Tags `vX.Y.Z` on upstream. They are cut from a release branch, so a release tag is usually **not** an ancestor of upstream `main`. Merge the tag, not `main`. |
| Version shown by the app | `version` in the root `Cargo.toml`. It comes with the merge; never edit it by hand. |
| Where the code lives | This checkout. It stays here; installing copies the built programs to the system. |
| How Bruno runs the fork | The system package `filmcraft` (`/usr/bin/filmcraft`, `/usr/bin/filmcraft-cli`), built from this checkout and installed in section 7. Its package version ends in `+fork.<commit>`. |
| Restore points | A tag `pre-<version>-merge` made before each update. |

The app shows an "update available" notice when the `version` it was built with is older than
the latest release. That notice is the usual reason Bruno asks for an update. Upstream's
notice has an "Update and Restart" button that installs the official build over the installed
package, which would replace the fork and lose our optimizations. The fork shows its own notice
instead, with that button greyed out (see the table below). The update is done here.

## What must survive: our optimizations

List our commits at any time with `git log --oneline --no-merges upstream/release..main`
(commits on `main` that are in no upstream release). The measured results are in
`plans/results.md`; `plans/` holds the plans of work not done yet (the plans of finished rounds
are in the Git history). In short:

| Optimization | What it does | Where it lives |
|---|---|---|
| Opacity masks on the GPU | A media clip with an opacity mask no longer renders on the CPU. | `crates/render/src/plan.rs` (`opacity_mask_op`, `MASK_PLANES`), `FxOp::Mask` in `crates/render/src/gpufx.rs`, `OP_MASK` in `crates/gpu/src/fx.rs` and `fx.wgsl` |
| Transform with its own shutter angle on the GPU | An adjustment layer with such a Transform no longer sends the whole frame to the CPU. | `FxOp::ResampleBlur`, `transform_resample`, `SHUTTER_SAMPLES` in `gpufx.rs`; `OP_RESAMPLE_ACC` in `fx.rs` / `fx.wgsl`; `crates/render/src/vfx.rs` |
| Five effects on the GPU | Luma Key, Rounded Crop, Drop Shadow, Noise (and legacy Noise), Ultra Key. | `crates/render/src/gpufx_more.rs` (ours entirely), their entries in `GPU_EFFECTS` in `gpufx.rs`, op codes 102–109 in `fx.rs` / `fx.wgsl` |
| Adjustment layers that keep part of the picture below | A layer moved or scaled by Motion, not opaque or with an opacity mask no longer sends the whole frame to the CPU (a 10 px nudge used to). | `adjustment_weight` in `crates/render/src/lib.rs`; `adjustment_ops`, `adjustment_plane`, `ADJUSTMENT_PLANES` and the `Adjust` arm of `execute_cpu` in `plan.rs`; `FxOp::MixBase` and `mix_base` in `gpufx.rs`; `OP_MIX_BASE`, the kept base texture (`mix_base`) and the table binding (binding 4, `Step::table`) in `fx.rs` / `fx.wgsl` |
| Three more effects on the GPU | Lens Distortion, Emboss, VR Digital Glitch (monoscopic). | `LensDistortion`, `Emboss`, `DigitalGlitch` in `gpufx_more.rs`; their entries in `GPU_EFFECTS` and `FxOp::eval`; op codes 111–113 |
| All of Color Grading on the GPU | Looks, Color Wheels, Curves, Input LUT, Look LUT, HSL Secondary and Sharpen (upstream runs only Basic, Creative sliders and Vignette there). | `grade`, `GradeAdvanced`, `GradeLut`, `GradeHsl` in `gpufx_more.rs`; `FxOp::Seq` and the tail of the `"lumetri"` arm of `FxOp::eval` in `gpufx.rs`; `lut_step` and op codes 114–118 in `fx.rs` / `fx.wgsl`; `boxes_for_gauss`, `median_filter`, `blur_plane` made `pub(crate)` in `effects.rs` |
| GPU placement of clips with a CPU-only effect | Such a media clip is uploaded at its own size, not as a full canvas. | `Unplaced`, `item_layer_unplaced` in `crates/render/src/lib.rs`; the CPU branch of `push_item` in `plan.rs` |
| Sources fetched side by side | The clips of one frame are decoded at the same time. | `prefetch_sources`, `media_requests` in `plan.rs`; the call in `crates/ui-egui/src/frames.rs` |
| No read-back of pictures nobody shows | After a jump, the hardware decoder does not copy back pictures before the wanted one. | `set_output_from` in `crates/codecs/src/video.rs`; `RETURN_BEFORE` in `crates/codecs/src/gop.rs`; `crates/platform/src/vaapi/{h264,hevc}.rs`, `vaapi.rs`, `hybrid.rs` |
| Benchmark | `--project`, `--sequence`, `--start`, scenarios `project` and `project-seek`. | `crates/ui-egui/examples/bench/playback.rs` |
| Effects limited by a mask of their own on the GPU | A masked effect no longer sends its clip's layer, or the whole frame under an adjustment layer, to the CPU. | `FxOp::Masked` in `crates/render/src/gpufx.rs`; `masked_op`, `mask_plane`, `has_masks` in `crates/render/src/plan.rs`; `masked_steps`, `Step::mask_begin` / `mask_mix` and the kept picture (`kept`) in `crates/gpu/src/fx.rs` (it reuses `OP_MIX_BASE`, no new op code) |
| Report of what renders on the CPU | `sequence.cpuReport` lists, without decoding, the clips, adjustment layers and transitions the GPU does not draw, with track, time and reason. Bruno's agents use it. | `crates/render/src/slow_paths.rs` (ours entirely); `adjustment_fx`, `AdjustmentCpu`, `adjustment_cx`, `transition_cpu`, `note_device`, `noted_device` in `plan.rs`; `cpu_report_json` in `crates/engine/src/previews.rs` and its `query!` line in `crates/engine/src/commands.rs`; the `note_device` call in `crates/ui-egui/src/panels/monitor.rs`; `docs/control-protocol.md` |
| Render bar that asks the planner | The red / yellow bar above the timeline (and what `Render Effects In to Out` renders) follows what this fork really sends to the CPU; upstream's estimate assumes every effect and adjustment layer is on the CPU. A red stretch's tooltip names the clip and the reason. | `gpu_fx_cost`, `gpu_layer_cost`, `cpu_layer_cost`, `layer_cost`, `estimate_cost`, `GPU_EFFECT_MS`, `GPU_GRADE_MS` in `crates/render/src/preview.rs`; `is_full_grade` in `slow_paths.rs`; `crates/ui-egui/src/cpu_report.rs` and its call in `crates/ui-egui/src/panels/timeline/ruler.rs`; one row at the end of `crates/ui-egui/src/i18n/es.tsv` |
| Update notice that cannot install | A newer release shows in our own notice, whose "Update and Restart" button is always greyed out; upstream's prompt, which installs the official build over the fork, never opens. Includes a "Don't show again for this version" checkbox that persists the skipped release tag in `fork-skipped-update.txt` inside FilmCraft's data directory so startup checks stay quiet until a different release arrives (manual Help ▸ Check for Updates still shows it). If upstream reworks `updates_ui.rs`, keep this: no check may hand a found release to the library's `Updater`. | `fork_updater`, `fork_notice`, `Found`, `FORK_SKIPPED_FILE`, `read_skipped_version`, `write_skipped_version`, `fork_skip_checked`, `fork_skipped`, `fork_skipped_path`, `fork_manual_check` and the tests `a_found_release_shows_the_fork_notice_and_not_the_installing_prompt`, `skipped_version_round_trips_on_disk` and `ticking_skip_suppresses_same_version_on_restart_and_shows_newer_version` in `crates/ui-egui/src/updates_ui.rs`; four rows at the end of `crates/ui-egui/src/i18n/es.tsv` |
| A file shown twice at once reads two copies | A clip that shows a file at the same time as a clip below it (lower track, or earlier on its track through a transition), at moments more than 0.5 s apart, reads a copy of the file with a decoder of its own; the two used to share one decoder that jumped back and forth at every frame (a screen recording full frame plus the same recording as a zoomed inset: 5 frames shown of 240). Clips that show the same moments still share one. Exports do the same with their own copies. | `crates/render/src/readers.rs` and `readers_tests.rs` (ours entirely); `reader_source` in the trait `SourceProvider` and the `readers::clip_source` call in `media_frame` in `crates/render/src/lib.rs`; the two `readers::clip_source` calls in `plan.rs` (`media_requests`, the GPU branch of `push_item`); `reader_source`, `Readers`, `MAX_READERS`, the `readers` field and its lines in `remove` and `clear` of `MediaPool`, and `own_readers` and `reader_source` of `PoolProvider` in `crates/engine/src/media_pool.rs`; `reader_source` of `JobProvider` in `crates/ui-egui/src/frames.rs`. Tests: `crates/render/src/readers_tests.rs` (which clip gets a copy), `crates/engine/src/readers_tests.rs` and `open_readers` in `media_pool.rs` (the pool opens, keeps and bounds the copies), `crates/ui-egui/src/frames_readers_tests.rs` (the monitors pass the copy on), each with its `mod` line in `crates/engine/src/lib.rs` and at the end of `frames.rs` |
| Render bar: decodes side by side, titles are not effects | The bar counts the decode of a frame's media clips once, as the slowest of them, because this fork decodes them at the same time (see "Sources fetched side by side"); upstream adds them up. The text and shape layers of a title are no longer priced as effects. Three stacked 1080p HEVC recordings under two titles at 60 fps were red (28 ms) and play in full. | `side_by_side_decode` and the decode lines of `estimate_cost` in `crates/render/src/preview.rs`; the `graphic::is_layer` filter in `gpu_fx_cost`; the test `layers_decoded_side_by_side_count_the_slowest_decode_and_titles_no_effects` in `preview_tests.rs` |
| VR Chromatic Aberrations on the GPU | The effect (monoscopic frames; over/under and side-by-side layouts stay on the CPU) no longer sends its clip, or the whole frame under an adjustment layer, to the CPU. On one adjustment layer over a whole 1080p60 sequence it took playback from 0 to about 545 frames of 600 and the render bar from all red to no red. The shader works out each pixel's shift from its own exact position, with its own sine, cosine and folding of angles (`small_sin_cos`, `sin_cos_turns`): the GPU's built-in ones are too rough near the frame's top and bottom rows. | `ChromaticAberrations` in `gpufx_more.rs`; its entry in `GPU_EFFECTS` and `FxOp::eval` in `gpufx.rs`; `chroma_step` and op code 119 (`OP_CHROMA`) in `fx.rs`; `OP_CHROMA`, `chroma`, `sample_wrap`, `small_sin_cos`, `sin_cos_turns` in `fx.wgsl`. Tests: its cases in `the_ops_render_what_the_cpu_effects_render` and `hostile_parameters_are_declined_or_bounded` in `gpufx_more.rs`, and `gpu_chromatic_aberrations_match_cpu` in `crates/gpu/src/fx_tests.rs` |
| Color Key on the GPU | A clip keyed with Color Key no longer renders on the CPU. A 3 s stretch with one keyed 1080p clip went from 16 to 133 frames shown of 180. | `ColorKey` in `gpufx_more.rs`; its entry in `GPU_EFFECTS` and `FxOp::eval` in `gpufx.rs`; op code 120 (`OP_COLOR_KEY`) in `fx.rs` and `fx.wgsl`. Tests: its cases in `the_ops_render_what_the_cpu_effects_render` and `hostile_parameters_are_declined_or_bounded` in `gpufx_more.rs`, and `gpu_color_key_matches_cpu` in `crates/gpu/src/fx_tests.rs` |
| App icon | A gold owl, so the fork is told apart from the installed FilmCraft. | `assets/app-icon/hicolor/*/apps/ai.storyteller.filmcraft.png` |

Each optimization has tests that compare it with the CPU renderer or count the work done. They
are part of the optimization: keep them, and fix them when upstream changes something they use.
Five upstream tests were changed on purpose, because they asserted the old slow behaviour:

- `transform_with_its_own_shutter_angle_runs_on_the_gpu_unless_it_shrinks` in `gpufx.rs`;
- `an_adjustment_layer_the_gpu_cant_run_plans_the_frame_on_the_cpu` in
  `crates/render/src/adjustment_tests.rs`: its shutter case shrinks the frame, its CPU-only effect
  is Twirl instead of Emboss, and its "opacity 50 %" and "Motion at 50 %" cases are gone (they run
  on the GPU now);
- `lumetri_unsupported_sections_fall_back` in `crates/gpu/src/fx_tests.rs`: only HDR and a Denoise
  window over 3 pixels still fall back;
- `need_classification_none_yellow_red` in `crates/render/src/preview_tests.rs` and
  `enter_renders_the_red_segment_and_leaves_the_yellow_one` in
  `crates/engine/src/previews_tests.rs`: their red clip has four effects without a GPU version
  (four heavy effects the GPU runs are yellow here).

If upstream edits those tests, keep our expectation.

What still renders on the CPU, by decision: blend modes other than Normal on an adjustment
layer, HDR sequences, titles and nested sequences with effects, and effects with no GPU version
(Twirl and others). `sequence.cpuReport` and the render bar name them. An effect upstream adds later has no GPU version here until one is written.

A mistake in `fx.wgsl` (even a reserved word used as a name) makes the whole effect stage fail
to start, and every effect then renders on the CPU without any error on screen. The GPU tests in
`crates/gpu` catch it: they fail with "effect image".

## 1. Before touching anything

1. `git status`. If the working tree has uncommitted changes, stop and ask Bruno. Do not stash,
   reset or commit his work to make room.
2. Check that FilmCraft is not running (`pgrep -a -x filmcraft`). If it is, ask Bruno to save
   and close it; it may hold unsaved work, and it must be closed for the installation. Never
   kill it.
3. Identify the target release. Use the one Bruno names. If he says "the latest", run
   `git fetch upstream --tags` and take the highest stable `vX.Y.Z` tag, then confirm on the
   official release page that it is a published release and not a draft or pre-release.
4. Check ancestry: `git merge-base --is-ancestor <last merged tag> <target tag>` should succeed.
   If it does not, the target is on another release line: report it and ask before merging.
5. Record the starting point: `git tag pre-<version>-merge` (for example `pre-0.21.0-merge`).

The disk is nearly full. Build only into this checkout's `target/`. Do not set
`CARGO_TARGET_DIR`, make another clone or worktree, or leave temporary folders behind.

**Clean up when testing is done.** Tests, `cargo check` and clippy build into `target/debug/`,
which grows by gigabytes with every round of changes and is never needed afterwards. Once the
tests of a task have passed (or the task ends), run `cargo clean --profile dev` from the
repository root. It removes only `target/debug/`; the release build in `target/release/`, which
the packaging uses, stays. Also delete any temporary folder you created, and report how much
space was freed.

## 2. Merge the release

```sh
git merge --no-edit vX.Y.Z
```

Use a merge, not a rebase: our commits keep their identity, and the next update only has to deal
with what changed since this one.

Bruno may have GitHub Desktop open. It shows a "Resolve conflicts before Merge" window while the
merge is in progress. Tell him not to click "Continue merge" or "Abort merge"; the commit is made
from here once the checks pass.

## 3. Resolve conflicts

A conflict means upstream changed lines next to ours. The rule for each one:

- **Both sides added something** (two sets of tests at the end of a file, two statements at the
  same spot): keep both. This was every conflict in the 0.20.1 update.
- **Upstream changed code our optimization calls or wraps:** keep our structure and bring
  upstream's change into it. Example from 0.20.1: upstream changed a line in the function we had
  split into `item_layer_unplaced`; the fix was to apply upstream's one-line change inside our
  version, not to take upstream's whole function back.
- **Upstream now does the same thing we do** (its own GPU version of one of our effects, its own
  mask path, its own seek change): keep ours as the path that runs, per the policy above. Then
  make sure the two do not collide; see the next list.
- **A file we never touched:** upstream's version, always.

After a merge, conflict or not, check these collisions by hand, because Git cannot see them:

- **Op code numbers.** Each GPU op has a number that must be the same in `crates/gpu/src/fx.rs`
  and `crates/gpu/src/fx.wgsl` and unique in both. Ours are 100–120. If upstream's numbering
  reaches that range, renumber ours in both files.
- **`GPU_EFFECTS` and the `match` in `FxOp::eval`** (`gpufx.rs`): an effect name must appear once.
  If upstream added one of ours, remove upstream's entry and arm so that ours runs, and say so in
  the report.
- **Struct fields.** Upstream adds fields to structs we build by hand, mainly `effects::FxCtx`.
  The compiler reports each place (`missing field`); copy the value from the surrounding context
  as upstream does in the neighbouring code. In 0.20.1 this was `mask_scale`, in two places.
- **Trait `VideoDecoder`** (`crates/codecs/src/video.rs`): our method `set_output_from` has a
  default body. A new upstream decoder needs nothing; a new upstream *wrapper* around a decoder
  must forward the call, as `hybrid.rs` does, or the seek gain is lost without any error.
- **Trait `SourceProvider`** (`crates/render/src/lib.rs`): our method `reader_source` has a
  default body that returns the shared source. A new upstream provider that *wraps* another (as
  `JobProvider` wraps `PoolProvider`) must forward it, as `JobProvider` does, or a file shown
  twice at once stalls again without any error. A new upstream place in `crates/render` that asks
  `sources.source(item.item)` for a clip's *video frames* must ask `readers::clip_source` instead
  (audio and frame-rate lookups keep `source`).
- **`estimate_cost`** (`crates/render/src/preview.rs`): if upstream adds a new kind of layer cost
  that includes a decode, our subtraction in `side_by_side` must still cover it, or the bar
  turns red again over stacked clips.

Do not use `unwrap`, `expect`, `panic!` or `unsafe` in a resolution (see AGENTS.md §0).

## 4. Build and check

All commands run from the repository root, in release mode, into `target/`.

```sh
cargo fmt --all -- --check
cargo build --release -p filmcraft -p filmcraft-cli
cargo build --release -p filmcraft-ui-egui --example bench_playback
cargo test --release -p filmcraft-render -p filmcraft-gpu -p filmcraft-codecs -p filmcraft-platform
cargo test --release -p filmcraft-ui-egui --lib
cargo test --release -p filmcraft-engine --lib
cargo clippy --release -p filmcraft-render -p filmcraft-gpu -p filmcraft-codecs -p filmcraft-platform -p filmcraft-engine -p filmcraft-ui-egui --all-targets -- -D warnings
```

The test build compiles code the app build does not, so a second round of `missing field`
errors in test helpers is normal; fix them the same way.

`filmcraft-engine` holds parts of our optimizations (the `sequence.cpuReport` command, the media
pool's copies for clips that read a file twice at once), so its tests run too.

One known failure, which is not ours and is not to be fixed: in `filmcraft-engine`,
`export_tests::every_builtin_preset_exports_and_ffprobe_confirms` fails at "APV 422-10" because
the `ffprobe` installed on this computer cannot read that codec. If it is the only failure and
fails at that preset, note it in the report and carry on. If it fails anywhere else, treat it like any
other failure.

Every other test must pass. A failing test in one of our areas means the merge broke an optimization
or upstream changed the picture it is compared with: find out which before changing the test.
Do not loosen a tolerance to make a test pass. A failing test in an area we never touched should
be checked against a clean copy of the release tag before it is set aside, and reported.

These are the checks the 0.20.1 update ran. The project's full gate, `cargo xtask ci`, was not
run then; run it if Bruno asks, and report which checks ran either way.

## 5. Confirm the speed is still there

This step decides whether the update kept the optimizations. Close other heavy programs first;
do not build while it runs.

The test projects are outside the repository, in
`/media/bruno/SSD 500 2 Linux/Software/Exporter test project/`. Never save or modify them.

**First check that the media of each tested sequence is there.** A file that is missing or
moved renders as a placeholder card, and a placeholder plays at full speed: the benchmark would
then show good numbers that test nothing. Define this function once (from the repository root),
then run it on a copy of each project in your scratch folder, with the sequence you benchmark:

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

```sh
check "<copy of the project>" "EDIT_PR_277 News Nov 02"
```

It prints nothing and succeeds when every file that sequence plays (nested sequences and
subclips included) is online. Files of the project that the sequence does not use are ignored.
If it prints a file, stop: do not benchmark that
project, and tell Bruno which project and which files. The fourth-round project's recordings are
in a folder named `Obs Recordings TEMPORARY`, so they may be cleared at some point. Do not edit a
project to point elsewhere.

Sequences: `EDIT_PR_277 News Nov 02` for `FULL TEST` and the `FX` projects of the five effects and
Twirl; `EDIT_PR_282 News Nov 02` for `FULL TEST 02` and every `FX Color Grading` project;
`04 Segundo corte` for `285 Gemini 4 NEON - Segundo corte`; `EDIT_PR_S0201 HITPAW` for
`S0201 HITPAW` and `S0201 HITPAW copy 02`.

```sh
P="/media/bruno/SSD 500 2 Linux/Software/Exporter test project/FULL TEST.fcproj"
B=target/release/examples/bench_playback
S="EDIT_PR_277 News Nov 02"
for start in 0 815 60; do
  "$B" --hw auto --scenario project --project "$P" --sequence "$S" --start $start --seconds 10 --res full
done
"$B" --hw auto --scenario project-seek --project "$P" --sequence "$S"
```

Read the `shown` column of each `project full play` row (frames shown out of 600 due), the
`lat50` / `lat95` columns of the `project-seek full seek` row (milliseconds to show a frame after
a random jump), and the `hardware decoding:` line.

| Run | What it exercises | After 0.20.1 | Without our optimizations |
|---|---|---|---|
| Play, start 0 | masked camera clip | 581 | 1 |
| Play, start 815 | Transform with its own shutter angle | 597 | 0 |
| Play, start 60 | Transform without it | 573 | 1 |
| Seek, `lat50` / `lat95` | jump latency | 291 / 441 ms | 606 / 907 ms |
| `hardware decoding:` | GPU decoding in use | 0 declined, 0 fallbacks | the same |

Runs vary by a few frames and a few tens of milliseconds. A play run that falls to a handful of
frames means that path went back to the CPU: one of the first three optimizations in the table of
section "What must survive" was lost in the merge. Seek times near the right-hand column mean the
last two were. Fix it before committing.

For the five effects, the same folder has `FX <effect> CAM.fcproj` and `FX <effect> ADJ.fcproj`
(the effect on the camera clip and on an adjustment layer). Run them when the merge touched
`gpufx.rs`, `gpufx_more.rs`, `fx.rs` or `fx.wgsl`, with the same `project` command. After our
work each showed 568–581 of 600; before, 0–4. `FX Twirl` is the control: it has no GPU version
and stays near 0.

A second project, `FULL TEST 02.fcproj` (sequence `EDIT_PR_282 News Nov 02`), exercises the
second round of optimizations. Run the same `project` command on it; frames shown of 600:

| Start | What it exercises | With our work | Without |
|---|---|---|---|
| 140 | adjustment layer nudged 10 px off the frame | 558 | 0 |
| 720 | the same with a Lens Distortion transition | 583 | 11 |
| 380 | Emboss and VR Digital Glitch transition | 569 | 544 |

`FX Color Grading CAM.fcproj` and `FX Color Grading ADJ.fcproj` (same sequence name, start 140)
carry a Color Grading with every section in use: 559 and 561 with our work. Without it the whole
effect renders on the CPU; a window that falls to a handful of frames means that was lost.

`FX Color Grading Masked CAM.fcproj` and `FX Color Grading Masked ADJ.fcproj` (same sequence) are
the same with a feathered mask on each Color Grading. They exercise effects limited by a mask of
their own. Frames shown of 600:

| Project | Start | With our work | Without |
|---|---|---|---|
| Masked CAM | 30 | 578 | 0 |
| Masked CAM | 140 | 562 | 0 |
| Masked ADJ | 140 | 555 | 0 |

A window that falls to a handful of frames means masked effects went back to the CPU.

A third project, `285 Gemini 4 NEON - Segundo corte.fcproj` (sequence `04 Segundo corte`),
exercises the fourth round: from 90.3 s to 93.7 s the same screen recording is on Video 1 and,
54 s further into it, on Video 2. Run the same `project` command on it; frames shown:

| Start, length | What it exercises | With our work | Without |
|---|---|---|---|
| 90, `--seconds 4` | the recording shown twice at once | 203 of 240 | 5 of 240 |
| 86, `--seconds 10` | the same, with the stretch before it | 563 of 600 | not measured |
| 80, 96, 300 (`--seconds 10`) | ordinary stretches, for comparison | 570, 587, 574 of 600 | the same |

A run at 90 that falls to a handful of frames means a file shown twice shares one decoder again
(see the `SourceProvider` collision in section 3). Also read the bar, which needs no playback:
`target/release/filmcraft-cli --project "<copy of the project>" exec sequence.renderBar` must
list no `"state": "red"` segment for that sequence (26 red segments before the fourth round).
Run it on a copy in the scratch folder: the projects are never modified.

A fourth project, `S0201 HITPAW.fcproj` (sequence `EDIT_PR_S0201 HITPAW`), has an adjustment
layer with VR Chromatic Aberrations over the whole sequence. Run the same `project` command on it
at starts 5, 30 and 50; frames shown of 600:

| Start | With our work | Without |
|---|---|---|
| 5 | 545 | 0 |
| 30 | 546 | 0 |
| 50 | 509 | not measured |

A window that falls to a handful of frames means VR Chromatic Aberrations went back to the CPU
(its entry in `GPU_EFFECTS`, or the effect stage failed to start). `sequence.renderBar` on a
copy of it must list no `"state": "red"` segment (all 28 were red before), and
`sequence.cpuReport` must list nothing. Its recordings are also in `Obs Recordings TEMPORARY`.

A fifth project, `S0201 HITPAW copy 02.fcproj` (same sequence name), has a clip keyed with Color
Key from 20.8 s to 23.9 s. Run the same `project` command with `--start 20.8 --seconds 3`: 133
frames shown of 180 with our work, 16 without. A run that falls to a handful of frames means
Color Key went back to the CPU. `sequence.cpuReport` on a copy of it must list nothing.

If upstream is now faster than us somewhere, that is not a reason to change anything; report it.

## 6. Commit

1. `git add -A` and check that `git status` shows no unmerged file and that
   `grep -rn "<<<<<<<\|>>>>>>>" crates apps` finds nothing.
2. Commit the merge with a message that names the release and says how each conflict was
   resolved. One commit: the merge and its fixes together. Do not push.
3. Confirm `target/release/filmcraft --version` prints the new version.
4. Add a line to the history below, in the same commit or a following one.

The report to Bruno comes after the installation (sections 7 and 8).

## 7. Install

Install only a committed merge that passed sections 4 and 5. The installation replaces the
`filmcraft` package on the system with one built from this checkout. It is an ordinary package
installation: Bruno is asked for his password.

**1. Build the install tree.** The project's own packaging script builds the two programs the
way official packages are built (locked dependencies, natural voices included) and lays out the
files as they go on the system:

```sh
packaging/linux/package.sh --formats tar
rm -rf dist/release
```

It leaves the tree in `target/linux-package/root/`. The `.tar.gz` it also writes into
`dist/release/` is not used, hence the `rm`. Do not ask for the `deb` format: it needs a tool
(`nfpm`) that is not installed here, and none is to be installed.

**2. Make the package** from that tree. Run this as one block, from the repository root:

```sh
set -e
V=$(awk -F'"' '/^\[workspace.package\]/{p=1} p&&/^version/{print $2; exit}' Cargo.toml)
PV="$V-1+fork.$(git rev-parse --short=8 HEAD)"
W=target/linux-package
rm -rf "$W/deb"; cp -R "$W/root" "$W/deb"; mkdir "$W/deb/DEBIAN"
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

The package is named `filmcraft`, like the official one, so installing it replaces whatever
`filmcraft` package is there (the official one the first time, the previous fork build later).
Nothing has to be uninstalled first. `dist/` is ignored by Git.

**3. Install it.** FilmCraft must be closed (`pgrep -a -x filmcraft` prints nothing).

```sh
sudo dpkg -i "dist/fork/filmcraft-$PV.deb"
```

`sudo` asks for Bruno's password. If you cannot show him a password prompt, ask through your
environment's secure secret prompt if it has one; otherwise give him that one command, with the
file name written out, to run himself. Never ask for the password in the conversation, and never
store it.

**4. Check the installation.**

```sh
dpkg -s filmcraft | grep '^Version'      # ends in +fork.<the merge commit>
/usr/bin/filmcraft --version              # the new release number
/usr/bin/filmcraft-cli --version
sha256sum /usr/bin/filmcraft target/linux-package/root/usr/bin/filmcraft   # the same hash twice
```

**5. Keep one way back.** In `dist/fork/`, keep the package just installed and the one before
it; delete older ones. To go back: `sudo dpkg -i dist/fork/<previous>.deb`.

Things to leave alone:

- **Bruno's launcher.** His menu entry (`~/.local/share/applications/ai.storyteller.filmcraft.desktop`)
  and the `filmcraft` command (`~/.local/bin/filmcraft`) start `/usr/bin/filmcraft` through a
  script of his outside this repository. They keep working because the package installs to the
  same paths. Do not edit them.
- **His settings and presets** in `~/.local/share/filmcraft/`. The package does not touch them.
- **`.mcp.json` in this repository**, which points at `target/release/filmcraft-cli`.

## 8. Report

Report to Bruno: the release merged, the conflicts and how they were resolved, anything of
upstream's that was set aside in favour of ours, the checks that ran and the ones that did not,
the benchmark numbers next to the table in section 5, the installed package version, and the
sizes of `target/` and `dist/`.

Launch the app only if Bruno asks. He normally opens it from his menu.

To undo an update that has not been pushed: reinstall the previous package (section 7, step 5),
then `git reset --hard pre-<version>-merge`. The reset discards the merge; do it only when Bruno
asks.

## Update history

| Date | Release | Base before | Conflicts | Result | Installed |
|---|---|---|---|---|---|
| 2026-11-14 | v0.20.1 (`cedf0c9b`) | upstream `main` at `0dba3b1e` (2026-11-10, version 0.17.0) | `crates/codecs/src/gop.rs`, `crates/codecs/src/gop/tests.rs`, `crates/render/src/lib.rs`; `mask_scale` added in `gpufx.rs` and `gpufx_more.rs` | Merge `28061b8e`. Play 581 / 597 / 573, seek 291 / 441 ms. | `0.20.1-1+fork.28061b8e`, over the official `0.20.1-1`. Built without the extra fonts (`CRAFT_FONTS_DIR` unset), by Bruno's choice. Reinstalled from later commits on the same base as rounds 2 and 3 of optimizations were added (2026-11-15). |
| 2026-11-28 | v0.21.0 (`1d72183d`) | `v0.20.1` (`cedf0c9b`), fork at `12212bcc` | `crates/platform/src/vaapi/tests.rs` (`chroma_stride` + `reads`), `crates/ui-egui/src/updates_ui.rs` (`rt.updater.run` + `fork_notice` and test signature); `TimedSource(s, item)` in `frames.rs`; `ItemKind::Script` in `slow_paths.rs` | Merge `c427ae65`. All 6 crate tests and clippy passed (only known APV 422-10 ffprobe failure); `bench_playback` omitted by Bruno's choice after interactive check in the running app. | `0.21.0-1+fork.c427ae65`, over `0.20.1-1+fork.12212bcc`. Built without the extra fonts (`CRAFT_FONTS_DIR` unset). |
| 2026-12-08 | v0.21.1 (`b2853f13`) | `v0.21.0` (`1d72183d`), fork at `b128e21d` | None (clean merge) | Merge `3da51736`. All 6 crate tests and clippy passed (only known APV 422-10 ffprobe failure); `bench_playback` on `FULL TEST` play 555 / 590 / 512, seek 377 / 645 ms (load ~13–15, 0 HW declines/fallbacks). | `0.21.1-1+fork.3da51736`, over `0.21.0-1+fork.b128e21d`. Built without the extra fonts (`CRAFT_FONTS_DIR` unset). |
