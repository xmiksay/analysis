//! The ```` ```chart ```` and ```` ```mermaid ```` blocks of a markdown text
//! (pure): found with pulldown-cmark (so a fence inside another code block
//! or an indented block is not one) and replaced, e.g. by an image
//! reference when a snapshot freezes them.

use std::ops::Range;

use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};

use super::RenderKind;

/// One block: its byte range in the text (the fences included), kind and body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fence {
    pub range: Range<usize>,
    pub kind: RenderKind,
    pub body: String,
}

/// The blocks of `md`, in text order (`options`: the reader's).
pub fn find(md: &str, options: Options) -> Vec<Fence> {
    let mut out = Vec::new();
    let mut open: Option<(Range<usize>, RenderKind, String)> = None;
    for (event, range) in Parser::new_ext(md, options).into_offset_iter() {
        match event {
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))) => {
                open = RenderKind::of_info(&info).map(|k| (range, k, String::new()));
            }
            Event::Text(t) => {
                if let Some((_, _, body)) = &mut open {
                    body.push_str(&t);
                }
            }
            Event::End(TagEnd::CodeBlock) => {
                if let Some((range, kind, body)) = open.take() {
                    out.push(Fence { range, kind, body });
                }
            }
            _ => {}
        }
    }
    out
}

/// `md` with each of `fences` (from [`find`] on `md`) replaced by
/// `with(i, fence)`; a block's line end is kept.
pub fn replace(
    md: &str,
    fences: &[Fence],
    mut with: impl FnMut(usize, &Fence) -> String,
) -> String {
    let mut out = String::with_capacity(md.len());
    let mut copied = 0;
    for (i, f) in fences.iter().enumerate() {
        if f.range.start < copied {
            continue;
        }
        out.push_str(md.get(copied..f.range.start).unwrap_or_default());
        out.push_str(&with(i, f));
        if md.get(..f.range.end).is_some_and(|s| s.ends_with('\n')) {
            out.push('\n');
        }
        copied = f.range.end;
    }
    out.push_str(md.get(copied..).unwrap_or_default());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts() -> Options {
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH
    }

    #[test]
    fn finds_chart_and_mermaid_blocks_only() {
        let md = "Intro\n\n```chart\nseries: a\n```\n\n~~~mermaid\npie\n\"A\": 1\n~~~\n\n```rust\nfn x() {}\n```\n\n    ```chart\n    indented: code\n\n````md\n```chart\nseries: nested\n```\n````\n\n> ```chart\n> series: q\n> ```\n";
        let f = find(md, opts());
        let kinds: Vec<(RenderKind, &str)> = f.iter().map(|x| (x.kind, x.body.as_str())).collect();
        assert_eq!(
            kinds,
            [
                (RenderKind::Chart, "series: a\n"),
                (RenderKind::Mermaid, "pie\n\"A\": 1\n"),
                (RenderKind::Chart, "series: q\n"),
            ]
        );
        let out = replace(md, &f, |i, _| format!("![block {i}](x/{i})"));
        assert!(
            out.starts_with("Intro\n\n![block 0](x/0)\n\n![block 1](x/1)\n\n```rust"),
            "{out}"
        );
        assert!(out.ends_with("> ![block 2](x/2)\n"), "{out}");
        assert!(out.contains("```chart\nseries: nested\n```"), "{out}");
    }

    #[test]
    fn an_unclosed_block_runs_to_the_end() {
        let md = "```chart\nseries: a";
        let f = find(md, opts());
        assert_eq!(f.len(), 1);
        assert_eq!(replace(md, &f, |_, _| "X".into()), "X");
    }
}
