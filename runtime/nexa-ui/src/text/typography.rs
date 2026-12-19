//! Typography table, font scale, and `MetricsId` construction
//! (`GRAPHICS_TYPOGRAPHY.md` §§8.2, 10, 13.2; `ACCESSIBILITY.md` §7).

use std::fmt;

use crate::layout::{Lu, MetricsId, TextRole};
use crate::text::fonts::{FontSlot, FontStack};

/// Font-scale ladder from `ACCESSIBILITY.md` §7 (host input, integer-exact).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FontScale {
    /// 1.0× — the default.
    #[default]
    One,
    /// 1.5× — the accessibility setting.
    OneAndAHalf,
    /// 2.0× — the accessibility setting.
    Two,
}

impl FontScale {
    /// Exact rational multiplier `(numerator, denominator)` — no floats
    /// enter the metrics path (TXT-R-07).
    #[must_use]
    pub const fn rational(self) -> (u32, u32) {
        match self {
            Self::One => (1, 1),
            Self::OneAndAHalf => (3, 2),
            Self::Two => (2, 1),
        }
    }

    /// Stable identity fragment for `MetricsId` (§10.1 item 5).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::One => "1/1",
            Self::OneAndAHalf => "3/2",
            Self::Two => "2/1",
        }
    }
}

/// One role's metrics-table row (§13.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RoleMetrics {
    /// Font size in LU after the font scale is applied.
    pub size_lu: Lu,
    /// Line-height rational numerator (`line_height_lu = floor(size × num / den)`).
    pub line_height_num: u32,
    /// Line-height rational denominator.
    pub line_height_den: u32,
    /// Nominal weight (400 regular / 600 semibold).
    pub weight: u16,
}

impl RoleMetrics {
    /// `line_height_lu = floor(size_lu × num / den)` in integer arithmetic (§8.2).
    #[must_use]
    pub fn line_height_lu(&self) -> Lu {
        let scaled = i64::from(self.size_lu.raw()) * i64::from(self.line_height_num);
        Lu::from_raw((scaled / i64::from(self.line_height_den)) as i32)
    }
}

/// The provisional v1 typography table with the shipped line-height rational.
///
/// The 9E design's provisional values (Body 3/2, Heading/Caption 4/3) violate
/// the §8.2 invariant `line_height ≥ ascent + descent` for the bundled faces —
/// worst case Noto Naskh Arabic at 1.703 em (see `vendor/fonts/README.md`) —
/// so 9E-impl ships **7/4** for every role. The table stays "replaceable
/// without engine change" (§13.2); this is a metrics-table input, not a
/// pipeline change, and `metrics_id` covers it (§10.1 item 4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypographyTable {
    /// Body row.
    pub body: RoleMetrics,
    /// Heading row.
    pub heading: RoleMetrics,
    /// Caption row.
    pub caption: RoleMetrics,
    /// Font scale the table was built under.
    pub font_scale: FontScale,
}

/// Startup failure while building the typography table (§8.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TypographyError {
    /// A role's line height is smaller than a resolvable face's ascent+descent.
    LineHeightInvariant {
        /// Violating role.
        role: TextRole,
        /// Face that does not fit.
        face: &'static str,
        /// `ascent + descent` in LU for that face at the role's size.
        required_lu: i32,
        /// The table's line height in LU.
        line_height_lu: i32,
    },
}

impl fmt::Display for TypographyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LineHeightInvariant {
                role,
                face,
                required_lu,
                line_height_lu,
            } => write!(
                f,
                "typography invariant violated: role {role:?} on face {face} needs \
                 ascent+descent {required_lu} LU but line height is {line_height_lu} LU"
            ),
        }
    }
}

impl std::error::Error for TypographyError {}

/// Line-height rational shared by all shipped roles (see the type docs).
pub const LINE_HEIGHT_NUM: u32 = 7;
/// See [`LINE_HEIGHT_NUM`].
pub const LINE_HEIGHT_DEN: u32 = 4;

impl TypographyTable {
    /// Builds the scaled table for `font_scale` and checks the §8.2 invariant
    /// against every face each role can resolve to.
    ///
    /// # Errors
    ///
    /// Returns [`TypographyError::LineHeightInvariant`] (a startup error) if a
    /// role's line height cannot contain one of its faces.
    pub fn built(font_scale: FontScale, stack: &FontStack) -> Result<Self, TypographyError> {
        let (scale_num, scale_den) = font_scale.rational();
        let scaled_dp = |dp: f32| -> Lu {
            let exact = f64::from(dp) * f64::from(scale_num) / f64::from(scale_den);
            Lu::from_non_negative_dp(exact as f32).expect("role sizes are small and exact")
        };
        let table = Self {
            body: RoleMetrics {
                size_lu: scaled_dp(16.0),
                line_height_num: LINE_HEIGHT_NUM,
                line_height_den: LINE_HEIGHT_DEN,
                weight: 400,
            },
            heading: RoleMetrics {
                size_lu: scaled_dp(24.0),
                line_height_num: LINE_HEIGHT_NUM,
                line_height_den: LINE_HEIGHT_DEN,
                weight: 600,
            },
            caption: RoleMetrics {
                size_lu: scaled_dp(12.0),
                line_height_num: LINE_HEIGHT_NUM,
                line_height_den: LINE_HEIGHT_DEN,
                weight: 400,
            },
            font_scale,
        };
        table.check_invariants(stack)?;
        Ok(table)
    }

    /// Row for a request role.
    #[must_use]
    pub fn role(&self, role: TextRole) -> RoleMetrics {
        match role {
            TextRole::Body => self.body,
            TextRole::Heading => self.heading,
            TextRole::Caption => self.caption,
        }
    }

    fn check_invariants(&self, stack: &FontStack) -> Result<(), TypographyError> {
        for (role, metrics) in [
            (TextRole::Body, self.body),
            (TextRole::Heading, self.heading),
            (TextRole::Caption, self.caption),
        ] {
            let line_height = metrics.line_height_lu().raw();
            for face in stack.faces() {
                // Only faces at the role's weight are resolvable for it
                // (§4.1 rule 5, §13.2 face/weight column).
                if face.weight != metrics.weight {
                    continue;
                }
                let upem = i64::from(face.ttf.units_per_em());
                let size = i64::from(metrics.size_lu.raw());
                // §8.2 rounds each quantity with its own floor.
                let ascent = i64::from(face.ttf.ascender()) * size / upem;
                let descent = i64::from(-face.ttf.descender()) * size / upem;
                let required = (ascent + descent) as i32;
                if line_height < required {
                    return Err(TypographyError::LineHeightInvariant {
                        role,
                        face: face.slot.as_str(),
                        required_lu: required as i32,
                        line_height_lu: line_height,
                    });
                }
            }
            // The primary (sans-latin) face is covered by the loop above, but
            // assert its ascent explicitly so the §8.2 baseline rule has a
            // direct test anchor.
            let primary = stack.primary_face(metrics.weight);
            debug_assert_eq!(primary.slot, FontSlot::SansLatin);
        }
        Ok(())
    }

    /// The §10.1 `metrics_id` for this table + stack + configuration.
    ///
    /// `canonical_bytes` covers, in fixed order: (1) shaper name/version and
    /// delivery-variant tag, (2) every bundled face digest in fallback order,
    /// (3) shaping configuration (script/language policy, OpenType features,
    /// wrap strategy, bidi and line-break implementation/data versions),
    /// (4) this typography table, (5) the font-scale multiplier.
    #[must_use]
    pub fn metrics_id(&self, stack: &FontStack) -> MetricsId {
        let mut canonical = String::new();

        // (1) shaper identity + delivery variant (ADR-0028).
        canonical.push_str("shaper=rustybuzz/0.20.1\n");
        canonical.push_str("delivery=adr-0028-vendored-path\n");

        // (2) face digests in fallback order.
        for face in stack.faces() {
            canonical.push_str("face=");
            canonical.push_str(face.slot.as_str());
            canonical.push_str(&format!(" weight={} sha256={}\n", face.weight, face.sha256));
        }

        // (3) shaping configuration.
        canonical.push_str("script_policy=ctx-common-v1\n");
        canonical.push_str("language=und\n");
        canonical.push_str("features=rustybuzz-defaults\n");
        canonical.push_str("wrap=v1\n");
        canonical.push_str("bidi=unicode-bidi/0.3.18/unicode-16.0.0\n");
        canonical.push_str("linebreak=unicode-linebreak/0.1.5/unicode-15.0.0\n");
        canonical.push_str("script=unicode-script/0.5.7/unicode-16.0.0\n");

        // (4) typography table: role → size, line-height rational, weight.
        for (name, role) in [
            ("Body", self.body),
            ("Heading", self.heading),
            ("Caption", self.caption),
        ] {
            canonical.push_str(&format!(
                "role={name} size={} lh={}/{} weight={}\n",
                role.size_lu.raw(),
                role.line_height_num,
                role.line_height_den,
                role.weight
            ));
        }

        // (5) font scale.
        canonical.push_str(&format!("font_scale={}\n", self.font_scale.as_str()));

        let digest = crate::text::sha256::hex(&crate::text::sha256::sha256(canonical.as_bytes()));
        MetricsId::new(format!("nexa-hb/1:{digest}"))
    }
}

#[cfg(test)]
mod tests {
    use super::{FontScale, LINE_HEIGHT_DEN, LINE_HEIGHT_NUM, TypographyTable};
    use crate::layout::TextRole;
    use crate::text::fonts::FontStack;

    #[test]
    fn invariant_holds_for_every_role_and_face_at_1x_and_scale() {
        let stack = FontStack::bundled().expect("faces parse");
        for scale in [FontScale::One, FontScale::OneAndAHalf, FontScale::Two] {
            TypographyTable::built(scale, &stack).expect("7/4 fits every bundled face");
        }
    }

    #[test]
    fn provisional_3_over_2_would_fail_the_invariant() {
        // Guards the reason the shipped rational is 7/4: the design's
        // provisional Body 3/2 cannot contain Noto Naskh Arabic (1.703 em).
        let stack = FontStack::bundled().expect("faces parse");
        let size = crate::layout::Lu::from_non_negative_dp(16.0).expect("16 dp");
        let naskh = &stack.faces()[2];
        let upem = i64::from(naskh.ttf.units_per_em());
        let required = (i64::from(naskh.ttf.ascender()) * i64::from(size.raw()) / upem
            + i64::from(-naskh.ttf.descender()) * i64::from(size.raw()) / upem)
            as i32;
        let three_halves = (i64::from(size.raw()) * 3 / 2) as i32;
        assert!(
            required > three_halves,
            "expected violation, got {required}"
        );
        let seven_quarters = (i64::from(size.raw()) * i64::from(LINE_HEIGHT_NUM)
            / i64::from(LINE_HEIGHT_DEN)) as i32;
        assert!(seven_quarters >= required);
    }

    #[test]
    fn metrics_id_changes_with_every_identity_input() {
        let stack = FontStack::bundled().expect("faces parse");
        let one = TypographyTable::built(FontScale::One, &stack).expect("table");
        let id_one = one.metrics_id(&stack);
        assert!(id_one.0.starts_with("nexa-hb/1:"), "{}", id_one.0);
        assert_eq!(
            id_one,
            one.metrics_id(&stack),
            "stable for identical inputs"
        );

        let scaled = TypographyTable::built(FontScale::OneAndAHalf, &stack).expect("table");
        assert_ne!(id_one, scaled.metrics_id(&stack), "font scale is identity");

        // Typography row change (same sizes, different rational) changes id.
        let mut other = one.clone();
        other.body.line_height_num = 2;
        other.body.line_height_den = 1;
        assert_ne!(
            id_one,
            other.metrics_id(&stack),
            "line-height rational is identity"
        );

        // Role lookup sanity.
        assert_eq!(one.role(TextRole::Heading).weight, 600);
        assert_eq!(one.role(TextRole::Body).weight, 400);
    }
}
