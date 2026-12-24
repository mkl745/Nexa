# PR #45 Android API 35 Failure Resolution Report

## Executive summary

**Resolution: stable at source-fix commit `a1f25e555ba73b0b425bf44456016aeba707b2bb`.** The earlier API 35 failure did not reproduce after the verifier gained command-level ADB diagnostics and bounded retries for safe, read-only evidence operations. Both the push and pull-request Android runs at that source head passed all four API jobs, and their published validator notices report the expected results. Rust/interop CI also passed. Before this report-only commit, GitHub reported PR #45 open with merge state `CLEAN`.

The exact ADB subcommand that failed on the original run **cannot be recovered**: the failed script collapsed several command statuses into one boolean, and both the log and evidence artifact downloads returned `EOF`. The new harness reports the exact command, status, and captured output if the failure recurs. No renderer failure or API-35-specific rendering/evidence defect was reproduced. This is classified as a **non-reproduced transient ADB/harness failure**, with the original subcommand retained as an explicit evidence gap rather than guessed.

No renderer semantics, Android ABI, accepted ADR-0035 policy, or documented limitation was changed. `OQ-ANI-03` and `OQ-RND-05` remain unresolved as before. 10.5j and Phase 11 were not started.

## Checkout, PR state, and safe drift recovery

- PR #45: [mkl745/Nexa#45](https://github.com/mkl745/Nexa/pull/45), base `main`, source branch `arena/54a23819-nexa`.
- On entry, the local branch pointer was at base commit `7b9faedde13dd510b7a80ec8bfaea07a61bb2ad2`, while GitHub reported PR head `91b70546b4aac0b7dc2519d9295d80ee1d5bff7f`. The remote-tracking branch was not present locally yet. The worktree contained 143 modified/untracked status entries, including unrelated local documentation and reports.
- Before alignment, a non-`.git` worktree file archive, tracked diff, and status snapshot were saved at `/tmp/nexa-pr45-api35-recovery-20261224T111418Z`. `git stash push --all` also preserved the drifted tracked, untracked, and ignored state as `stash@{0}` (`Arena drift backup before PR45 Android API35 resolution`). The stash was retained and not applied over the PR branch; none of that content was included in this task's commits.
- Fetched the PR branch and fast-forwarded the current branch with `git merge --ff-only origin/arena/54a23819-nexa` from `7b9faed` to `91b7054`. No force-push, reset, rebase, branch switch, or history rewrite was used.
- The fetched/pushed history contained the 10.5i commits `cbe2d13`, `86b606a`, `c3cc442`, `625d60a`, and `dec92ec`; the stabilization commits `f00782d`, `6edb102`, and `e3dc43d`; and report commit `91b70546`.
- The verifier change was committed and pushed as `a1f25e555ba73b0b425bf44456016aeba707b2bb`. At that code head, `git status` was clean and local `HEAD` matched the PR source SHA. The report is a separate, documentation-only commit following the tested code commit.

## Original API 35 failure: observed facts and evidence gap

The failing run was the PR-event Android workflow [51529478957](https://github.com/mkl745/Nexa/actions/runs/51529478957), at source SHA `91b70546b4aac0b7dc2519d9295d80ee1d5bff7f`.

- Failed job/check run: **API 35 Canvas pixels + 9D input (x86_64)**, job/check-run ID `159253158860`.
- Failed step: **Boot emulator, install APK, launch and verify** (step 5). The later **Upload verification evidence** step succeeded.
- The available annotation said `emulator verify: install/launch/evidence retrieval failed` and included `NEXA_UI_OK` and `NEXA_PIXEL_OK` runtime markers. Its recent-log excerpt had no `NexaInput` success marker. The runtime pixel marker is not the Python artifact validator result.
- Direct log retrieval was attempted more than once with `gh run view ... --job 159253158860 --log`; each request ended with `EOF` from `results-receiver.actions.githubusercontent.com`.
- The GitHub API exposed artifact metadata for `nexa-verify-evidence-api-35` (artifact ID `17745880336`, 65,445 bytes, not expired), but `gh run download` also returned `EOF` from the artifact blob host. The artifact contents therefore were not inspectable from this sandbox.
- The original `.github/scripts/android-emulator-verify.sh` used one aggregate `fail` flag. Any of these commands could set it without recording which one: `adb install -r .../app-debug.apk`; `adb shell am start -W -n dev.nexa.app/.NexaActivity`; `adb shell input keyevent 66`; `adb shell input keyevent 61`; `adb logcat -d -v threadtime`; or one of the three `adb exec-out run-as dev.nexa.app cat files/nexa-canvas.{png,frame.json,evidence.json}` reads.
- `adb logcat -c` was warning-only, and screen capture used `|| true`, so neither can account for that aggregate failure. The Python pixel-artifact validator runs after the aggregate-failure branch, so it was not reached on the failed run.

**Exact original failing subcommand: unavailable.** The precise evidence gap is the old harness's unlabelled aggregate status plus inaccessible runner log/artifact contents. The available evidence places the failure in the verifier step after the UI/render markers, but does not identify which ADB operation returned nonzero. The absent input marker also means the original run did not establish a successful Enter/Tab dispatch; it does not prove that input dispatch was the command that failed.

## Classification and focused change

The failure was not reproduced as an API-35 rendering or pixel-validator defect. The original verifier did not report a renderer exception or failed pixel assertion; it stopped in its pre-validator aggregate ADB-failure path. At the fixed source head, both push and PR-event API 35 jobs passed without an ADB-retry warning. I therefore classify it as a non-reproduced transient ADB/verifier-harness failure while keeping the exact original ADB command explicitly unknown.

Focused change in commit `a1f25e5`:

1. **`.github/scripts/android-emulator-verify.sh`** now records each critical ADB command and its exit status separately, retains command output/stderr beside the uploaded evidence, and includes the command plus output tail in GitHub error annotations. The final summary also lists every failed command instead of only saying “install/launch/evidence retrieval failed.”
2. The script retries up to three times, one second apart, only for idempotent reads: API/ABI probes, PID lookup, logcat dump, and app-private `run-as ... cat` evidence reads. APK installation, activity launch, Enter, and Tab remain single-attempt operations; in particular, key events are never replayed, avoiding duplicate activation or altered focus semantics. Optional screenshot behavior remains non-fatal.
3. **`.github/scripts/test_android_emulator_diagnostics.py`** now exercises a one-time `run-as` read failure that succeeds on retry, a persistent evidence-read failure that names the exact command and attempt count even when UI/pixel markers exist, and an Enter command failure that is attributed without retry. Existing API 26/30/31 synthetic coverage remains passing.

No files under the renderer/runtime implementation or renderer policy were changed. No NIDL, Android ABI, OQ, or limitations text was changed. The prior limitation that API 26–30 report shaped text as unsupported remains intact.

Local checks at the code head passed:

```text
bash -n .github/scripts/android-emulator-verify.sh                         PASS
python3 -m py_compile .github/scripts/test_android_emulator_diagnostics.py  PASS
python3 .github/scripts/test_android_emulator_diagnostics.py               PASS
  PASS: PNG filters 0–4, RGB/RGBA decoding, CRCs, and dimensions
  PASS: API 31 Font.Builder receives a direct buffer
  PASS: runtime pixel diagnostics report counts and preserve exact focus pixels
  PASS: primary fill validation accepts visible clipped pixels and rejects no fill
  PASS: API 31 full / API 26+30 unsupported modes and mismatch diagnostics
  PASS: fake-ADB API 31/26/30 scripts, bounded read retries, exact failure attribution, and missing-marker context
git diff --check                                                        PASS
```

## Observed reruns at code head `a1f25e5`

These are completed GitHub runs at the full source SHA above, not a claim based only on committed changes:

- Push Nexa CI [51573976716](https://github.com/mkl745/Nexa/actions/runs/51573976716): **success** (MSRV fmt/Clippy/tests, interop, Rust 1.100.1 gates, docs).
- PR Nexa CI [51573983928](https://github.com/mkl745/Nexa/actions/runs/51573983928): **success** (same required Nexa CI gates).
- Push Android [51573976741](https://github.com/mkl745/Nexa/actions/runs/51573976741): **success**, all four API jobs green.
- PR Android [51573983931](https://github.com/mkl745/Nexa/actions/runs/51573983931): **success**, all four API jobs green.

The PR-run check results and validator notices were read from GitHub check-run APIs. Push-run validator notices matched. Per-API results:

| API | Push job | PR job | Observed validator output |
|---|---|---|---|
| 26 | [159400467885](https://github.com/mkl745/Nexa/actions/runs/51573976741/job/159400467885) — pass | [159400669750](https://github.com/mkl745/Nexa/actions/runs/51573983931/job/159400669750) — pass | `NEXA_TEXT_UNSUPPORTED_OK api=26 size=320x480 color_type=6 visible_pixels=2436 glyph_ink_pixels=0 focus_pixels=106 glyph_runs=5 glyphs=46 theme=nexa-light display_list_hash=fnv1a64:0b428dc1058595ea pixel_sha256=00427acab4d24c3160aa4882d58f43ec4a5c7c585326cf5738d06f4df4a6af93` |
| 30 | [159400467962](https://github.com/mkl745/Nexa/actions/runs/51573976741/job/159400467962) — pass | [159400669771](https://github.com/mkl745/Nexa/actions/runs/51573983931/job/159400669771) — pass | `NEXA_TEXT_UNSUPPORTED_OK api=30 size=320x480 color_type=6 visible_pixels=2436 glyph_ink_pixels=0 focus_pixels=106 glyph_runs=5 glyphs=46 theme=nexa-light display_list_hash=fnv1a64:0b428dc1058595ea pixel_sha256=00427acab4d24c3160aa4882d58f43ec4a5c7c585326cf5738d06f4df4a6af93` |
| 31 | [159400467908](https://github.com/mkl745/Nexa/actions/runs/51573976741/job/159400467908) — pass | [159400669725](https://github.com/mkl745/Nexa/actions/runs/51573983931/job/159400669725) — pass | `NEXA_PIXEL_ARTIFACT_OK api=31 size=320x480 color_type=6 visible_pixels=4259 glyph_ink_pixels=338 focus_pixels=151 glyph_runs=5 glyphs=46 theme=nexa-light display_list_hash=fnv1a64:4063bd516ac76276 pixel_sha256=fac4e43ada799b5ff71dca4d6d9cbc761648c3017a48ae15704f28171cade0a6` |
| 35 | [159400467881](https://github.com/mkl745/Nexa/actions/runs/51573976741/job/159400467881) — pass | [159400669831](https://github.com/mkl745/Nexa/actions/runs/51573983931/job/159400669831) — pass | `NEXA_PIXEL_ARTIFACT_OK api=35 size=320x480 color_type=6 visible_pixels=4259 glyph_ink_pixels=338 focus_pixels=151 glyph_runs=5 glyphs=46 theme=nexa-light display_list_hash=fnv1a64:4063bd516ac76276 pixel_sha256=fac4e43ada799b5ff71dca4d6d9cbc761648c3017a48ae15704f28171cade0a6` |

The API 35 annotation on the PR run contains the validator notice and no ADB-retry warning. Thus the API 35 harness completed its Enter/Tab checks and evidence validation successfully on the new source head. `gh pr checks 45` showed required checks passing; `gh pr view 45` reported `OPEN` / `CLEAN` at `a1f25e5`. The manual/opt-in OQ-3 job remained skipped as designed.

## Stability verdict and handoff

**Stable at tested source head `a1f25e5`: all four Android APIs were observed green in both push and pull-request runs, with validator output available from check-run notices.** The original API 35 subcommand remains unknown because its runner log and artifact could not be fetched; this uncertainty is recorded rather than silently converted into a renderer diagnosis. The committed verifier now preserves the needed command-level evidence and retries only safe reads.

The follow-up report commit is documentation-only and does not change the tested source. Keep `OQ-ANI-03` and `OQ-RND-05` open, retain the API 26–30 unsupported-shaped-text limitation, and begin no 10.5j or Phase 11 work as part of this task.
