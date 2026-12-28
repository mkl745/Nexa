//! Deterministic TUI frame projection (PREVIEW_ARCHITECTURE §5, ADR-0032).
//!
//! Projects a committed `nexa_ui::Node` tree to a fixed-width text frame —
//! the preview's "what the TUI would show" surface. Pure function of
//! `(tree, viewport, dir, placeholders)`: identical inputs always produce
//! byte-identical frames. This is a **projection**, not an interactive
//! terminal; on-screen host rendering stays out of scope (Workstream 2).

use nexa_ui::{Node, PropValue};

use crate::errors::Placeholder;

/// Project `root` to a deterministic frame of `viewport` (width, height)
/// lines. `dir` is `"ltr"` or `"rtl"` (rtl mirrors row cell order).
#[must_use]
pub fn render_frame(
    root: Option<&Node>,
    viewport: (u32, u32),
    dir: &str,
    placeholders: &[Placeholder],
) -> String {
    render_frame_annotated(root, viewport, dir, placeholders, None)
}

/// [`render_frame`] plus exactly one `[transition: …]` annotation footer
/// when `transition` is `Some` (ADR-0052); passing `None` is byte-identical
/// to `render_frame`.
#[must_use]
pub fn render_frame_annotated(
    root: Option<&Node>,
    viewport: (u32, u32),
    dir: &str,
    placeholders: &[Placeholder],
    transition: Option<&str>,
) -> String {
    let (width, height) = (viewport.0.max(1) as usize, viewport.1.max(1) as usize);
    let mut lines: Vec<String> = Vec::new();
    if let Some(node) = root {
        layout(node, width, dir, 0, &mut lines);
    } else {
        lines.push("∅ (no committed tree)".to_string());
    }
    if !placeholders.is_empty() {
        lines.push("─".repeat(width.min(4)));
        for placeholder in placeholders {
            lines.push(placeholder.label.clone());
        }
    }
    if let Some(annotation) = transition {
        lines.push(format!(
            "[transition: {annotation} (static projection, not animated)]"
        ));
    }
    // Clip to the viewport; pad so the frame shape is stable.
    lines.truncate(height);
    while lines.len() < height {
        lines.push(String::new());
    }
    lines
        .iter()
        .map(|l| clip_pad(l, width))
        .collect::<Vec<_>>()
        .join("\n")
}

fn clip_pad(line: &str, width: usize) -> String {
    let mut out: String = line.chars().take(width).collect();
    while out.chars().count() < width {
        out.push(' ');
    }
    out
}

/// One laid-out block: its lines at natural width (before clipping).
fn layout(node: &Node, width: usize, dir: &str, depth: usize, out: &mut Vec<String>) {
    let indent = "  ".repeat(depth);
    match node.kind.as_str() {
        "Text" => {
            let text = prop_str(&node.props, "text");
            out.push(format!("{indent}{text}"));
        }
        "Button" => {
            let label = prop_str(&node.props, "label");
            let props = &node.props;
            let enabled = props
                .iter()
                .find(|(n, _)| n == "enabled")
                .is_none_or(|(_, v)| !matches!(v, PropValue::Bool(false)));
            let token = if enabled {
                format!("[{label}]")
            } else {
                format!("({label})")
            };
            out.push(format!("{indent}{token}"));
        }
        "TextField" => {
            let value = prop_str(&node.props, "value");
            let placeholder = prop_str(&node.props, "placeholder");
            let shown = if value.is_empty() { placeholder } else { value };
            out.push(format!("{indent}|{shown}|"));
        }
        "Image" => {
            let source = prop_str(&node.props, "source");
            out.push(format!("{indent}<Image {source}>"));
        }
        "Spacer" => {
            let size = prop_f64(&node.props, "size") as usize;
            out.push(format!("{indent}{}", " ".repeat(size.min(width))));
        }
        "Column" => {
            out.push(format!("{indent}┌─"));
            for child in &node.children {
                layout(child, width, dir, depth + 1, out);
            }
            out.push(format!("{indent}└─"));
        }
        "Row" => {
            let gap = prop_f64(&node.props, "gap") as usize;
            let mut cells: Vec<String> = Vec::new();
            for child in &node.children {
                let mut sub = Vec::new();
                layout(child, width, dir, 0, &mut sub);
                cells.push(sub.join(" "));
            }
            if dir == "rtl" {
                cells.reverse();
            }
            let sep = " ".repeat(gap);
            out.push(format!("{indent}{}", cells.join(&sep)));
        }
        "Stack" => {
            for (i, child) in node.children.iter().enumerate() {
                let mut sub = Vec::new();
                layout(child, width, dir, depth + 1, &mut sub);
                if i == 0 {
                    out.extend(sub);
                } else {
                    // Overlays annotate the base layer deterministically.
                    out.push(format!("{indent}· overlay {}", sub.join(" ")));
                }
            }
        }
        "Scroll" => {
            for child in &node.children {
                layout(child, width, dir, depth, out);
            }
        }
        "Fragment" => {
            for child in &node.children {
                layout(child, width, dir, depth, out);
            }
        }
        other => {
            out.push(format!("{indent}<{other}>"));
            for child in &node.children {
                layout(child, width, dir, depth + 1, out);
            }
        }
    }
}

fn prop_str(props: &[(String, PropValue)], name: &str) -> String {
    props
        .iter()
        .find(|(n, _)| n == name)
        .map_or_else(String::new, |(_, v)| match v {
            PropValue::Str(s) => s.clone(),
            PropValue::I64(i) => i.to_string(),
            PropValue::U64(u) => u.to_string(),
            PropValue::F64(f) => f.to_string(),
            PropValue::U32(u) => u.to_string(),
            _ => String::new(),
        })
}

fn prop_f64(props: &[(String, PropValue)], name: &str) -> f64 {
    props
        .iter()
        .find(|(n, _)| n == name)
        .map_or(0.0, |(_, v)| match v {
            PropValue::F64(f) => *f,
            PropValue::F32(f) => f64::from(*f),
            PropValue::I64(i) => *i as f64,
            PropValue::U64(u) => *u as f64,
            _ => 0.0,
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use nexa_ui::{Context, Key};

    fn text(s: &str) -> Node {
        Node {
            kind: "Text".to_string(),
            ctx: Context::child(&Context::root(), 0, Key::none()),
            props: vec![
                ("text".to_string(), PropValue::Str(s.to_string())),
                ("role".to_string(), PropValue::U32(0)),
            ],
            children: Vec::new(),
        }
    }

    fn column(children: Vec<Node>) -> Node {
        Node {
            kind: "Column".to_string(),
            ctx: Context::child(&Context::root(), 0, Key::none()),
            props: vec![("children".to_string(), PropValue::Nodes(children.clone()))],
            children,
        }
    }

    #[test]
    fn frames_are_deterministic_and_clipped_to_the_viewport() {
        let tree = column(vec![text("hello"), text("world")]);
        let a = render_frame(Some(&tree), (10, 4), "ltr", &[]);
        let b = render_frame(Some(&tree), (10, 4), "ltr", &[]);
        assert_eq!(a, b, "same inputs -> byte-identical frames");
        let lines: Vec<&str> = a.lines().collect();
        assert_eq!(lines.len(), 4);
        assert!(lines.iter().all(|l| l.chars().count() == 10));
        assert!(a.contains("hello"));
    }

    #[test]
    fn placeholders_render_as_visible_gap_labels() {
        let tree = text("x");
        let frame = render_frame(Some(&tree), (40, 6), "ltr", &[Placeholder::limit("frames")]);
        assert!(frame.contains("[preview limit exceeded: frames]"));
    }

    #[test]
    fn rtl_mirrors_row_cells() {
        let row = Node {
            kind: "Row".to_string(),
            ctx: Context::root(),
            props: vec![
                ("gap".to_string(), PropValue::F64(1.0)),
                (
                    "children".to_string(),
                    PropValue::Nodes(vec![text("A"), text("B")]),
                ),
            ],
            children: vec![text("A"), text("B")],
        };
        let ltr = render_frame(Some(&row), (20, 2), "ltr", &[]);
        let rtl = render_frame(Some(&row), (20, 2), "rtl", &[]);
        assert!(ltr.starts_with("A B"));
        assert!(rtl.starts_with("B A"));
    }
}
