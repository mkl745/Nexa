//! Control probe: same I/O as `shape`, but no shaper code, so `size` differences are the
//! shaper's cost.
//!
//! Usage: `control [text]`

use std::env;

fn main() {
    let text = env::args()
        .nth(1)
        .unwrap_or_else(|| "Hello, phase 09 typography — 16 dp body text.".to_string());
    // Touch the same amount of formatting machinery as `shape` so the delta is not an
    // artifact of one binary pulling in `format!`/`println!` and the other not.
    let chars = text.chars().count();
    let advance = chars as i32 * 128;
    println!("glyphs={chars} advance={advance}");
}
