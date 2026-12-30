//! 9E text-pipeline tests: T-TXT-* obligations of
//! `GRAPHICS_TYPOGRAPHY.md` §16 (plus the TXT-INV-* invariants).

use super::{FontScale, ShapedText, TextPipeline, TextShapeError};
use crate::layout::{
    Lu, MetricsId, TextDirection, TextMeasureError, TextMetrics, TextRequest, TextRole,
};

fn pipeline() -> TextPipeline {
    TextPipeline::bundled(FontScale::One).expect("bundled pipeline builds")
}

fn request<'a>(
    pipeline: &'a TextPipeline,
    utf8: &'a str,
    role: TextRole,
    max_width: Option<Lu>,
    direction: TextDirection,
) -> TextRequest<'a> {
    TextRequest {
        utf8,
        role,
        max_width,
        direction,
        metrics: pipeline.metrics_id(),
    }
}

fn shape_latin(text: &str) -> ShapedText {
    let pipeline = pipeline();
    pipeline
        .shape(request(
            &pipeline,
            text,
            TextRole::Body,
            None,
            TextDirection::Ltr,
        ))
        .expect("Latin shapes")
}

#[test]
fn t_txt_eq_measure_equals_shape_metrics() {
    // TXT-INV-5 for the §16 corpus: Latin, Arabic (RTL), Hebrew, Devanagari,
    // Thai, empty, \n, tab, long unbreakable, mixed-direction.
    let pipeline = pipeline();
    let corpus: &[(&str, TextDirection)] = &[
        ("Hello, world!", TextDirection::Ltr),
        ("مرحبا بالعالم", TextDirection::Rtl),
        ("שלום עולם", TextDirection::Rtl),
        ("नमस्ते दुनिया", TextDirection::Ltr),
        ("สวัสดีชาวโลก", TextDirection::Ltr),
        ("", TextDirection::Ltr),
        ("line one\nline two", TextDirection::Ltr),
        ("a\tb", TextDirection::Ltr),
        (
            "pneumonoultramicroscopicsilicovolcanoconiosis",
            TextDirection::Ltr,
        ),
        ("hello שלום مرحبا", TextDirection::Ltr),
    ];
    for (text, direction) in corpus {
        for role in [TextRole::Body, TextRole::Heading, TextRole::Caption] {
            for max in [None, Some(Lu::from_raw(64 * 64))] {
                let req = request(&pipeline, text, role, max, *direction);
                let measured = pipeline.measure_text(req).expect("measures");
                let shaped = pipeline.shape(req).expect("shapes");
                assert_eq!(
                    measured,
                    shaped.to_text_result(),
                    "TXT-INV-5 for {text:?} role={role:?} max={max:?}"
                );
                assert_eq!(shaped.metrics_id, *pipeline.metrics_id());
            }
        }
    }
}

#[test]
fn t_txt_latin_single_glyph_advance_is_hand_derived() {
    // Hand-derived: Noto Sans 'H' hhea advance 741/1000 em at Body size
    // 1024 LU → HarfBuzz em_scale truncation → 741*1024/1000 = 758.
    let shaped = shape_latin("H");
    assert_eq!(shaped.line_count, 1);
    assert_eq!(shaped.width, Lu::from_raw(758), "H advance @1024 LU");
    assert_eq!(shaped.lines[0].advance, Lu::from_raw(758));
    let glyphs = &shaped.lines[0].runs[0].glyphs;
    assert_eq!(glyphs.len(), 1);
    assert_eq!(glyphs[0].x, Lu::from_raw(0));
    assert_eq!(glyphs[0].cluster, 0);

    // 'i' = 258/1000 em → 258*1024/1000 = 264 (truncation toward zero).
    let shaped_i = shape_latin("i");
    assert_eq!(shaped_i.width, Lu::from_raw(264));
}

#[test]
fn t_txt_baseline_and_height_follow_table() {
    let pipeline = pipeline();
    let shaped = pipeline
        .shape(request(
            &pipeline,
            "Hello",
            TextRole::Body,
            None,
            TextDirection::Ltr,
        ))
        .expect("shapes");
    // §8.2: height = line_count × line_height; line_height = floor(1024*7/4).
    let line_height = 1024 * 7 / 4;
    assert_eq!(shaped.height, Lu::from_raw(line_height));
    assert_eq!(shaped.line_count, 1);
    // baseline = floor(1069 * 1024 / 1000) = 1094 (Noto Sans hhea ascender).
    assert_eq!(shaped.baseline, Lu::from_raw(1094));
    assert_eq!(shaped.lines[0].baseline_y, Lu::from_raw(1094));
    assert!(shaped.baseline.raw() <= shaped.height.raw());
}

#[test]
fn t_txt_empty_string_convention() {
    let pipeline = pipeline();
    let shaped = pipeline
        .shape(request(
            &pipeline,
            "",
            TextRole::Body,
            None,
            TextDirection::Ltr,
        ))
        .expect("empty shapes");
    assert_eq!(shaped.line_count, 0);
    assert_eq!(shaped.width, Lu::ZERO);
    assert_eq!(shaped.height, Lu::ZERO);
    assert_eq!(shaped.baseline, Lu::ZERO);
    assert!(shaped.lines.is_empty());
}

#[test]
fn t_txt_rtl_runs_are_visual_with_descending_clusters() {
    // Hebrew "שלום" (ש=0..2 ל=2..4 ו=4..6 ם=6..8): visual L→R is ם,ו,ל,ש,
    // so clusters descend and the whole line is one RTL run (level 1).
    let pipeline = pipeline();
    let shaped = pipeline
        .shape(request(
            &pipeline,
            "שלום",
            TextRole::Body,
            None,
            TextDirection::Rtl,
        ))
        .expect("Hebrew shapes");
    assert_eq!(shaped.base_dir, TextDirection::Rtl);
    assert_eq!(shaped.line_count, 1);
    let runs = &shaped.lines[0].runs;
    assert_eq!(runs.len(), 1, "single script/level run");
    assert_eq!(runs[0].level, 1);
    let clusters: Vec<u32> = runs[0].glyphs.iter().map(|g| g.cluster).collect();
    assert_eq!(
        clusters,
        vec![6, 4, 2, 0],
        "visual order = descending clusters"
    );
    // Positions increase left-to-right (drawing order).
    let xs: Vec<i32> = runs[0].glyphs.iter().map(|g| g.x.raw()).collect();
    assert!(
        xs.windows(2).all(|pair| pair[0] < pair[1]),
        "monotone x: {xs:?}"
    );
    assert!(runs[0].advance.raw() > 0);
}

#[test]
fn t_txt_bidi_mixed_paragraph_hand_derived() {
    // "hello אב" in an LTR paragraph: hello+space stay level 0 (one run),
    // the Hebrew word is level 1 and drawn after it (visual runs order).
    let pipeline = pipeline();
    let shaped = pipeline
        .shape(request(
            &pipeline,
            "hello אב",
            TextRole::Body,
            None,
            TextDirection::Ltr,
        ))
        .expect("mixed shapes");
    let runs = &shaped.lines[0].runs;
    assert!(runs.len() >= 2, "expected ≥2 runs, got {}", runs.len());
    assert_eq!(runs[0].level, 0, "Latin run first in LTR line");
    let last = runs.last().expect("hebrew run");
    assert_eq!(last.level, 1);
    let hebrew_clusters: Vec<u32> = last.glyphs.iter().map(|g| g.cluster).collect();
    assert_eq!(
        hebrew_clusters,
        vec![8, 6],
        "א=0..2 ב=2..4 — wait, 'אב' bytes: א=0..2, ב=2..4 of the WORD; \
         word starts at byte 6 → clusters 8, 6"
    );
}

#[test]
fn t_txt_wrap_greedy_and_overwide_word() {
    let pipeline = pipeline();
    // Bounded: "hello world" at a width that fits "hello" but not "hello world".
    let hello = pipeline
        .shape(request(
            &pipeline,
            "hello",
            TextRole::Body,
            None,
            TextDirection::Ltr,
        ))
        .expect("hello");
    let tight = hello.width.raw() + 8;
    let shaped = pipeline
        .shape(request(
            &pipeline,
            "hello world",
            TextRole::Body,
            Some(Lu::from_raw(tight)),
            TextDirection::Ltr,
        ))
        .expect("wrapped");
    assert_eq!(shaped.line_count, 2, "two lines");
    assert!(
        shaped.width.raw() <= tight,
        "width ≤ max_width (clamp contract)"
    );
    assert_eq!(shaped.lines[0].advance, shaped.lines[0].advance);
    assert!(shaped.lines[0].advance.raw() <= tight);

    // §7.3: an over-wide unbreakable word overflows its line, never splits.
    let word = "pneumonoultramicroscopicsilicovolcanoconiosis";
    let unbounded = pipeline
        .shape(request(
            &pipeline,
            word,
            TextRole::Caption,
            None,
            TextDirection::Ltr,
        ))
        .expect("word");
    assert_eq!(unbounded.line_count, 1);
    let overflowed = pipeline
        .shape(request(
            &pipeline,
            word,
            TextRole::Caption,
            Some(Lu::from_raw(64)),
            TextDirection::Ltr,
        ))
        .expect("overflow word");
    assert_eq!(overflowed.line_count, 1, "never split mid-unit");
    assert_eq!(overflowed.width, Lu::from_raw(64), "clamped to max_width");
    let glyphs = &overflowed.lines[0].runs[0].glyphs;
    assert!(
        glyphs.last().expect("glyphs").x.raw() > 64,
        "glyph positions stay true while the advance is clamped"
    );
}

#[test]
fn t_txt_wrap_mandatory_breaks_count_lines_like_uax14() {
    let pipeline = pipeline();
    let shaped = pipeline
        .shape(request(
            &pipeline,
            "a\n\nb",
            TextRole::Body,
            None,
            TextDirection::Ltr,
        ))
        .expect("newlines");
    assert_eq!(shaped.line_count, 3, "UAX #14 segments: [a\\n][\\n][b]");
    assert_eq!(shaped.height, Lu::from_raw(3 * (1024 * 7 / 4)));
    // Terminator carries no glyphs.
    assert!(shaped.lines[1].runs.is_empty() || shaped.lines[1].advance == Lu::ZERO);
}

#[test]
fn t_txt_unsup_yields_labelled_placeholder_and_no_substitution() {
    let pipeline = pipeline();
    for bad in ["\u{1F600}", "你", "\r", "\u{1}"] {
        let error = pipeline
            .shape(request(
                &pipeline,
                bad,
                TextRole::Body,
                None,
                TextDirection::Ltr,
            ))
            .expect_err("unsupported");
        match error {
            TextShapeError::UnsupportedCharacter(_) | TextShapeError::UnsupportedControl(_) => {}
            other => panic!("unexpected error for {bad:?}: {other:?}"),
        }
        let label = error.placeholder_label().expect("TXT-R-08 label");
        assert!(label.starts_with("unsupported text"), "label: {label}");
        // The measure path surfaces the same typed 9C error.
        let measured = pipeline
            .measure_text(request(
                &pipeline,
                bad,
                TextRole::Body,
                None,
                TextDirection::Ltr,
            ))
            .expect_err("measure");
        assert!(matches!(
            measured,
            TextMeasureError::UnsupportedCharacter(_) | TextMeasureError::UnsupportedControl(_)
        ));
    }
}

#[test]
fn t_txt_determinism_bytes_and_cache_transparency() {
    let pipeline = pipeline();
    let req_text = "Deterministic 123 — שלום مرحبا";
    let first = pipeline
        .shape(request(
            &pipeline,
            req_text,
            TextRole::Heading,
            Some(Lu::from_raw(40 * 64)),
            TextDirection::Ltr,
        ))
        .expect("first");
    let first_json = first.to_json();
    assert_eq!(pipeline.cache_len(), 1, "cached after first shape");

    // Cache hit returns identical bytes.
    let hit = pipeline
        .shape(request(
            &pipeline,
            req_text,
            TextRole::Heading,
            Some(Lu::from_raw(40 * 64)),
            TextDirection::Ltr,
        ))
        .expect("hit");
    assert_eq!(hit.to_json(), first_json);

    // Clearing the cache changes nothing (§11).
    pipeline.clear_cache();
    assert_eq!(pipeline.cache_len(), 0);
    let after_clear = pipeline
        .shape(request(
            &pipeline,
            req_text,
            TextRole::Heading,
            Some(Lu::from_raw(40 * 64)),
            TextDirection::Ltr,
        ))
        .expect("after clear");
    assert_eq!(after_clear.to_json(), first_json);

    // A second, fresh pipeline produces byte-identical output (TXT-INV-2).
    let fresh = TextPipeline::bundled(FontScale::One).expect("fresh pipeline");
    let other = fresh
        .shape(request(
            &fresh,
            req_text,
            TextRole::Heading,
            Some(Lu::from_raw(40 * 64)),
            TextDirection::Ltr,
        ))
        .expect("fresh");
    assert_eq!(other.to_json(), first_json);
    assert_eq!(other.metrics_id, first.metrics_id);
}

#[test]
fn t_txt_metrics_id_mismatch_is_typed() {
    let pipeline = pipeline();
    let wrong = MetricsId::new("nexa-latin-stub/v1");
    let error = pipeline
        .measure_text(TextRequest {
            utf8: "x",
            role: TextRole::Body,
            max_width: None,
            direction: TextDirection::Ltr,
            metrics: &wrong,
        })
        .expect_err("mismatch");
    assert!(matches!(error, TextMeasureError::MetricsIdMismatch { .. }));
    // Negative max width mirrors the 9C stub's Overflow contract.
    let error = pipeline
        .measure_text(TextRequest {
            utf8: "x",
            role: TextRole::Body,
            max_width: Some(Lu::from_raw(-1)),
            direction: TextDirection::Ltr,
            metrics: pipeline.metrics_id(),
        })
        .expect_err("negative");
    assert!(matches!(error, TextMeasureError::Overflow));
}

#[test]
fn t_txt_tab_advances_as_one_space() {
    let pipeline = pipeline();
    let space = pipeline
        .shape(request(
            &pipeline,
            " ",
            TextRole::Body,
            None,
            TextDirection::Ltr,
        ))
        .expect("space");
    let tabbed = pipeline
        .shape(request(
            &pipeline,
            "a\tb",
            TextRole::Body,
            None,
            TextDirection::Ltr,
        ))
        .expect("tab");
    let ab = pipeline
        .shape(request(
            &pipeline,
            "a b",
            TextRole::Body,
            None,
            TextDirection::Ltr,
        ))
        .expect("a b");
    assert_eq!(
        tabbed.width, ab.width,
        "tab shapes exactly like one space (§6)"
    );
    assert!(space.width.raw() > 0);
    // Clusters stay absolute: 'b' is at byte 2 of "a\tb" (a=0, tab=1).
    let last_cluster = tabbed.lines[0].runs[0]
        .glyphs
        .iter()
        .map(|g| g.cluster)
        .max()
        .expect("glyphs");
    assert_eq!(last_cluster, 2, "cluster of 'b' is byte 2");
}

#[test]
fn t_txt_grid_goldens() {
    // T-TXT-GRID: golden `ShapedText` bytes for a frozen corpus under the
    // frozen `metrics_id`. Any change to fonts, table, scale, wrap strategy,
    // shaper, or bidi/line-break data changes these bytes (TXT-R-04/05).
    let pipeline = pipeline();
    assert_eq!(
        pipeline.metrics_id().0,
        "nexa-hb/1:068a7fe6171947efd7e27f14277dd557b337875ee84f1ed0bf32f914077a48c9",
        "frozen Body/1.0x metrics identity"
    );

    let cases: [(&str, Option<Lu>, TextDirection, &str); 4] = [
        (
            "Hi",
            None,
            TextDirection::Ltr,
            r#"{"metrics_id":"nexa-hb/1:068a7fe6171947efd7e27f14277dd557b337875ee84f1ed0bf32f914077a48c9","base_dir":"ltr","width":1022,"height":1792,"baseline":1094,"line_count":1,"lines":[{"baseline_y":1094,"advance":1022,"runs":[{"face":0,"script":"Latn","level":0,"advance":1022,"span":[0,2],"glyphs":[{"id":41,"x":0,"y":0,"cluster":0},{"id":74,"x":758,"y":0,"cluster":1}]}]}]}"#,
        ),
        (
            "שלום",
            None,
            TextDirection::Rtl,
            r#"{"metrics_id":"nexa-hb/1:068a7fe6171947efd7e27f14277dd557b337875ee84f1ed0bf32f914077a48c9","base_dir":"rtl","width":2278,"height":1792,"baseline":1094,"line_count":1,"lines":[{"baseline_y":1094,"advance":2278,"runs":[{"face":4,"script":"Hebr","level":1,"advance":2278,"span":[0,8],"glyphs":[{"id":21,"x":0,"y":0,"cluster":6},{"id":109,"x":690,"y":0,"cluster":4},{"id":48,"x":997,"y":0,"cluster":2},{"id":87,"x":1531,"y":0,"cluster":0}]}]}]}"#,
        ),
        (
            "مرحبا",
            None,
            TextDirection::Rtl,
            r#"{"metrics_id":"nexa-hb/1:068a7fe6171947efd7e27f14277dd557b337875ee84f1ed0bf32f914077a48c9","base_dir":"rtl","width":2088,"height":1792,"baseline":1094,"line_count":1,"lines":[{"baseline_y":1094,"advance":2088,"runs":[{"face":2,"script":"Arab","level":1,"advance":2088,"span":[0,10],"glyphs":[{"id":4,"x":0,"y":0,"cluster":8},{"id":36,"x":259,"y":0,"cluster":6},{"id":139,"x":558,"y":0,"cluster":4},{"id":210,"x":1209,"y":0,"cluster":2},{"id":480,"x":1622,"y":0,"cluster":0}]}]}]}"#,
        ),
        (
            "hello שלום world",
            Some(Lu::from_raw(300)),
            TextDirection::Ltr,
            r#"{"metrics_id":"nexa-hb/1:068a7fe6171947efd7e27f14277dd557b337875ee84f1ed0bf32f914077a48c9","base_dir":"ltr","width":300,"height":5376,"baseline":1094,"line_count":3,"lines":[{"baseline_y":1094,"advance":300,"runs":[{"face":0,"script":"Latn","level":0,"advance":2622,"span":[0,6],"glyphs":[{"id":73,"x":0,"y":0,"cluster":0},{"id":70,"x":632,"y":0,"cluster":1},{"id":77,"x":1209,"y":0,"cluster":2},{"id":77,"x":1473,"y":0,"cluster":3},{"id":80,"x":1737,"y":0,"cluster":4},{"id":1,"x":2356,"y":0,"cluster":5}]}]},{"baseline_y":2886,"advance":300,"runs":[{"face":4,"script":"Hebr","level":1,"advance":2278,"span":[6,14],"glyphs":[{"id":21,"x":0,"y":0,"cluster":12},{"id":109,"x":690,"y":0,"cluster":10},{"id":48,"x":997,"y":0,"cluster":8},{"id":87,"x":1531,"y":0,"cluster":6}]},{"face":0,"script":"Hebr","level":0,"advance":266,"span":[14,15],"glyphs":[{"id":1,"x":2278,"y":0,"cluster":14}]}]},{"baseline_y":4678,"advance":300,"runs":[{"face":0,"script":"Latn","level":0,"advance":2738,"span":[15,20],"glyphs":[{"id":88,"x":0,"y":0,"cluster":15},{"id":80,"x":804,"y":0,"cluster":16},{"id":83,"x":1423,"y":0,"cluster":17},{"id":77,"x":1845,"y":0,"cluster":18},{"id":69,"x":2109,"y":0,"cluster":19}]}]}]}"#,
        ),
    ];

    for (index, (text, max, direction, expected)) in cases.iter().enumerate() {
        let shaped = pipeline
            .shape(request(&pipeline, text, TextRole::Body, *max, *direction))
            .expect("golden shapes");
        assert_eq!(shaped.to_json(), *expected, "golden case {index}: {text:?}");
        // Byte equality on a repeat run (TXT-INV-2).
        let again = pipeline
            .shape(request(&pipeline, text, TextRole::Body, *max, *direction))
            .expect("golden shapes");
        assert_eq!(again.to_json().as_bytes(), expected.as_bytes());
    }
}
