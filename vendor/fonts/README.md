# Bundled font stack (`vendor/fonts`)

Phase 09 9E-impl — the MVP 4 bundled font stack required by
`docs/ui/GRAPHICS_TYPOGRAPHY.md` §4.1 (faces identified by content digest, fixed
fallback order, no system font in the parity path). These are the only faces the
engine may measure or draw with in the cross-host parity path (TXT-R-01/TXT-R-02).

Emoji and CJK are **not** in this stack (OQ-TXT-03 stays open; the design's MVP 4
default defers them to the labelled unsupported-text path, TXT-R-08).

## Pinned set (subsetted; `noto/`)

All faces are subsets of the Noto hinted statics from
`github.com/notofonts/noto-fonts`, commit
`ffebf8c1ee449e544955a7e813c54f9b73848eac`, path `hinted/ttf/<family>/`.
Licensed **SIL Open Font License 1.1** (kept verbatim as `noto/OFL.txt`;
upstream `LICENSE` is the same file).

Stack order (the fallback order; `FaceIndex` in `GlyphRun` is the index here):

| # | Slot | Face | Weight | Original bytes | Subset bytes | sha256 (subset) |
|---|---|---|---|---:|---:|---|
| 0 | `sans-latin` | `NotoSans-Regular.ttf` | 400 | 569,208 | 116,720 | `e07f719176365ad0f9b360ef0744fb515a86a2d3312526c384af1af1248d4d65` |
| 1 | `sans-latin` | `NotoSans-SemiBold.ttf` | 600 | 572,924 | 116,844 | `287ac9bd0534731e4725565a9a1c0216242cbc181fab3d462e473af524a5c38d` |
| 2 | `sans-arabic` | `NotoNaskhArabic-Regular.ttf` | 400 | 178,388 | 110,196 | `866e55bd34196cf1a45a0366d51a098e862abfa2325694f1f7c3aa40d1ca90fe` |
| 3 | `sans-arabic` | `NotoNaskhArabic-SemiBold.ttf` | 600 | 184,376 | 110,064 | `b18106d929625c8aa6ab43b67aeb0667eae85b262bdc1b1ecb26626f1254c7ea` |
| 4 | `sans-hebrew` | `NotoSansHebrew-Regular.ttf` | 400 | 26,900 | 14,036 | `1dc7a81f65d3f7a053ca1a1618c06c0dcc14b5327704bd29cc44cf83d8efd795` |
| 5 | `sans-hebrew` | `NotoSansHebrew-SemiBold.ttf` | 600 | 27,260 | 14,196 | `21caa0af74c59950423ee0bae3b900fbf28fbb29ad9ba8e18c17012f1df58240` |
| 6 | `sans-devanagari` | `NotoSansDevanagari-Regular.ttf` | 400 | 219,212 | 129,552 | `68fd130eb2ae0dbb651401c526f867b1e92021cb15d11df492228ec50aebb55c` |
| 7 | `sans-devanagari` | `NotoSansDevanagari-SemiBold.ttf` | 600 | 224,040 | 128,596 | `2b973d1fcc406914304849000f4a7356ea6867a13ec30a1c3fe7becf12859860` |
| 8 | `sans-thai` | `NotoSansThai-Regular.ttf` | 400 | 37,752 | 18,132 | `c25066a895a2ad4ccc27ca48499994033a67f0fabe25abaa0a8303ef5d93b411` |
| 9 | `sans-thai` | `NotoSansThai-SemiBold.ttf` | 600 | 38,496 | 18,032 | `0f8af9ad6c7bfcd5fb88ff668cda9093f5208f67d05eb3b207b4c0c48ed3f6b4` |

Totals: **2,078,556 bytes original → 776,368 bytes subsetted** (the design's
§4.1 estimate was 0.8–2.0 MiB before subsetting — actual 1.98 MiB, inside the
band; measured after-subset payload is 758 KiB). All ten faces report
`units_per_em = 1000`.

Coverage (the MVP 4 script set, OQ-TXT-03 recommendation as implemented):

- **Latin/Greek/Cyrillic + punctuation/digits** (Noto Sans): U+0020–007E,
  U+00A0–017F, U+0370–03FF, U+0400–04FF, U+2000–206F, U+2070–209F,
  U+20A0–20BF, U+2212 (the last range is requested; Noto Sans itself maps no
  U+2212 glyph, so `−` takes the unsupported-text path — honest, labelled).
- **Arabic/Persian/Urdu** (Noto Naskh Arabic): U+0600–06FF, U+0750–077F,
  U+08A0–08FF, U+FB50–FDFF, U+FE70–FEFF.
- **Hebrew** (Noto Sans Hebrew): U+0590–05FF, U+FB1D–FB4F.
- **Devanagari** (Noto Sans Devanagari): U+0900–097F, U+200B–200F,
  U+A8E0–A8FF.
- **Thai** (Noto Sans Thai): U+0E00–0E7F, U+200B–200F.

## Regenerating (network + `fonttools` required; not part of `cargo build`)

`cargo build` never runs a generator: the subsetted TTFs above are the committed,
digest-pinned artifact (same convention as `vendor/text-shaper`). Reproduce with:

```sh
git clone --depth 1 --filter=blob:none --sparse https://github.com/notofonts/noto-fonts
cd noto-fonts && git sparse-checkout set hinted/ttf/NotoSans hinted/ttf/NotoNaskhArabic \
  hinted/ttf/NotoSansHebrew hinted/ttf/NotoSansDevanagari hinted/ttf/NotoSansThai
git checkout ffebf8c1ee449e544955a7e813c54f9b73848eac
python3 -m pip install fonttools
python3 -m fontTools.subset <in.ttf> --unicodes="<ranges above>" --layout-features='*' \
  --no-hinting --name-IDs='*' --name-languages='*' --name-legacy --output-file=<out.ttf>
```

Subsetting is deterministic (two runs are byte-identical, verified 2026-12-19);
any byte change changes the face digest and therefore `MetricsId`
(`GRAPHICS_TYPOGRAPHY.md` §10).

## Metrics that matter to the engine

| Face family | hhea ascender | hhea descender | `(asc+desc)/upem` |
|---|---:|---:|---:|
| Noto Sans | 1069 | −293 | 1.362 |
| Noto Naskh Arabic | 1069 | −634 | **1.703** |
| Noto Sans Hebrew | 1068 | −292 | 1.360 |
| Noto Sans Devanagari | 896 | −408 | 1.304 |
| Noto Sans Thai | 1061 | −450 | 1.511 |

The worst case (Naskh, 1.703 em) is what forces the shipped typography table's
line-height rational to **7/4** for every role: the 9E-design provisional values
(3/2 Body, 4/3 Heading/Caption) violate the `GRAPHICS_TYPOGRAPHY.md` §8.2
invariant `line_height ≥ ascent + descent` for the bundled faces. The table is
declared provisional and "replaceable without engine change", so 9E-impl ships
7/4 and records the change in `reports/PHASE_09_9E_IMPL_REPORT.md` §4.

## Licenses

SIL Open Font License 1.1 (`noto/OFL.txt`). The subsets retain the full name
records (copyright and license) required by OFL §3. No other font files exist in
this repository.
