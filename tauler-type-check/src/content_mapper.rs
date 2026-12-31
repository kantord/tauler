//! Serves `layout.op.mdx` files to the checker as JavaScript: the body below the
//! frontmatter, unchanged.

use std::io;

use optative_script::content_mapper::{self, Language, MapError, VirtualFile};
use tauler_core::frontmatter::{split_frontmatter, FrontmatterSplit};

/// Answers the checker over stdin and stdout until it is done.
pub fn serve() -> io::Result<()> {
    content_mapper::serve(
        "tauler",
        |_path, source| body(source),
        io::stdin().lock(),
        io::stdout().lock(),
    )
}

fn body(source: &str) -> Result<VirtualFile, MapError> {
    let start = match split_frontmatter(source) {
        FrontmatterSplit::NoFrontmatter => 0,
        FrontmatterSplit::Frontmatter { body, .. } => source.len() - body.len(),
        FrontmatterSplit::UnterminatedFrontmatter => {
            return Err(MapError {
                message: "Unterminated frontmatter: no closing `---` line was found.".to_string(),
                range: 0.."---".len(),
            });
        }
    };
    let mut file = VirtualFile::new(Language::Jsx);
    file.push_verbatim(source, start..source.len());
    Ok(file)
}
