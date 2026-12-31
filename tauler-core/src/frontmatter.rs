//! Splitting a `layout.op.mdx` into its YAML frontmatter and its JS body. Here rather than
//! in `tauler` so that tools which do not draw read a layout file the same way.

/// Outcome of [`split_frontmatter`]: whether `source` opened with a YAML frontmatter
/// block, and what's on each side of it.
#[derive(Debug, PartialEq)]
pub enum FrontmatterSplit<'a> {
    /// `source` does not open with a `---` line: there is no frontmatter at all, and the
    /// entire input is the body (the caller already holds `source` for that; this variant
    /// carries nothing further).
    NoFrontmatter,
    /// A closed `---`...`---` block was found. `frontmatter` is the raw lines between the
    /// fences, trailing newline kept and not trimmed; `body` is everything after the
    /// closing fence's line, unchanged.
    Frontmatter { frontmatter: &'a str, body: &'a str },
    /// `source` opens with a `---` line but no later line is exactly `---`: a typo'd or
    /// missing closing fence. Kept distinct from `NoFrontmatter` so a broken fence doesn't
    /// silently vanish into "no config".
    UnterminatedFrontmatter,
}

/// Splits a leading YAML frontmatter block off `source`, if present — a line that is
/// exactly `---`, then arbitrary lines, then another line that is exactly `---`. Plain
/// text search, not markdown parsing (tauler's layout body is never markdown — see
/// docs/adr/0036's revision).
pub fn split_frontmatter(source: &str) -> FrontmatterSplit<'_> {
    let (first_line, rest_start) = match source.find('\n') {
        Some(newline) => (&source[..newline], newline + 1),
        None => (source, source.len()),
    };
    if first_line != "---" {
        return FrontmatterSplit::NoFrontmatter;
    }

    let rest = &source[rest_start..];
    let mut search_pos = 0;
    loop {
        let remaining = &rest[search_pos..];
        match remaining.find('\n') {
            Some(newline) => {
                let line = &remaining[..newline];
                if line == "---" {
                    let frontmatter = &rest[..search_pos];
                    let body = &rest[search_pos + newline + 1..];
                    return FrontmatterSplit::Frontmatter { frontmatter, body };
                }
                search_pos += newline + 1;
            }
            None => {
                if remaining == "---" {
                    let frontmatter = &rest[..search_pos];
                    return FrontmatterSplit::Frontmatter {
                        frontmatter,
                        body: "",
                    };
                }
                return FrontmatterSplit::UnterminatedFrontmatter;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_frontmatter_no_leading_fence_returns_no_frontmatter() {
        let source = "import { h } from 'esto'\n\n<Panel />\n";

        assert_eq!(split_frontmatter(source), FrontmatterSplit::NoFrontmatter);
    }

    #[test]
    fn split_frontmatter_well_formed_block_splits_frontmatter_and_body() {
        let source = "---\ntheme:\n  mode: light\n---\n<Panel />\n";

        assert_eq!(
            split_frontmatter(source),
            FrontmatterSplit::Frontmatter {
                frontmatter: "theme:\n  mode: light\n",
                body: "<Panel />\n",
            }
        );
    }

    #[test]
    fn split_frontmatter_unterminated_block_is_distinct_from_no_frontmatter() {
        // Opens with `---` but never closes: a typo'd closing fence must not silently
        // read as "no frontmatter at all" (which would swallow the whole block, YAML
        // and all, into the JS body).
        let source = "---\ntheme:\n  mode: light\n";

        assert_eq!(
            split_frontmatter(source),
            FrontmatterSplit::UnterminatedFrontmatter
        );
        assert_ne!(
            split_frontmatter(source),
            FrontmatterSplit::NoFrontmatter,
            "an unterminated fence must not be treated the same as no frontmatter"
        );
    }

    #[test]
    fn split_frontmatter_only_closes_on_the_first_closing_fence() {
        // A `---` line further down, inside the body, must not be mistaken for the
        // frontmatter's closing fence.
        let source = "---\ntheme:\n  mode: light\n---\n<Panel />\n---\nmore\n";

        assert_eq!(
            split_frontmatter(source),
            FrontmatterSplit::Frontmatter {
                frontmatter: "theme:\n  mode: light\n",
                body: "<Panel />\n---\nmore\n",
            }
        );
    }

    #[test]
    fn split_frontmatter_closing_fence_at_eof_yields_empty_body() {
        let source = "---\ntheme:\n  mode: light\n---\n";

        assert_eq!(
            split_frontmatter(source),
            FrontmatterSplit::Frontmatter {
                frontmatter: "theme:\n  mode: light\n",
                body: "",
            }
        );
    }
}
