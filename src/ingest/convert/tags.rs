//! What the HTML converters do with each tag name (static atoms: a match is
//! an integer comparison).

use html5ever::tokenizer::TokenSinkResult;
use html5ever::tokenizer::states::RawKind;
use html5ever::{LocalName, local_name};

/// Elements without content or end tag.
pub fn is_void(name: &LocalName) -> bool {
    matches!(
        *name,
        local_name!("area")
            | local_name!("base")
            | local_name!("basefont")
            | local_name!("bgsound")
            | local_name!("br")
            | local_name!("col")
            | local_name!("embed")
            | local_name!("frame")
            | local_name!("hr")
            | local_name!("img")
            | local_name!("input")
            | local_name!("keygen")
            | local_name!("link")
            | local_name!("meta")
            | local_name!("param")
            | local_name!("source")
            | local_name!("track")
            | local_name!("wbr")
    )
}

/// Elements left out with all their content (`noscript` is kept: no script
/// runs here).
pub fn is_dropped(name: &LocalName) -> bool {
    matches!(
        *name,
        local_name!("script")
            | local_name!("style")
            | local_name!("template")
            | local_name!("head")
            | local_name!("title")
            | local_name!("svg")
            | local_name!("math")
            | local_name!("iframe")
            | local_name!("object")
            | local_name!("applet")
            | local_name!("embed")
            | local_name!("noembed")
            | local_name!("noframes")
            | local_name!("frameset")
            | local_name!("canvas")
            | local_name!("select")
            | local_name!("option")
            | local_name!("optgroup")
            | local_name!("datalist")
            | local_name!("button")
            | local_name!("textarea")
            | local_name!("input")
    )
}

/// The tokenizer state a start tag switches to, as a browser's tree builder
/// would (raw text is never markup). The sink must drop the raw text of
/// dropped elements itself: the element may lie beyond the stack's capacity.
pub fn switch(name: &LocalName) -> TokenSinkResult<()> {
    match *name {
        local_name!("script") => TokenSinkResult::RawData(RawKind::ScriptData),
        local_name!("style")
        | local_name!("xmp")
        | local_name!("iframe")
        | local_name!("noembed")
        | local_name!("noframes") => TokenSinkResult::RawData(RawKind::Rawtext),
        local_name!("title") | local_name!("textarea") => TokenSinkResult::RawData(RawKind::Rcdata),
        local_name!("plaintext") => TokenSinkResult::Plaintext,
        _ => TokenSinkResult::Continue,
    }
}

/// Elements that may stay in `head` (any other start tag closes it).
pub fn in_head(name: &LocalName) -> bool {
    matches!(
        *name,
        local_name!("base")
            | local_name!("basefont")
            | local_name!("bgsound")
            | local_name!("link")
            | local_name!("meta")
            | local_name!("title")
            | local_name!("style")
            | local_name!("script")
            | local_name!("noscript")
            | local_name!("template")
            | local_name!("head")
    )
}

/// Block elements without markdown of their own: paragraph separators.
pub fn is_block(name: &LocalName) -> bool {
    matches!(
        *name,
        local_name!("address")
            | local_name!("article")
            | local_name!("aside")
            | local_name!("body")
            | local_name!("caption")
            | local_name!("center")
            | local_name!("details")
            | local_name!("dialog")
            | local_name!("dir")
            | local_name!("div")
            | local_name!("dl")
            | local_name!("dt")
            | local_name!("dd")
            | local_name!("fieldset")
            | local_name!("figcaption")
            | local_name!("figure")
            | local_name!("footer")
            | local_name!("form")
            | local_name!("header")
            | local_name!("hgroup")
            | local_name!("legend")
            | local_name!("main")
            | local_name!("menu")
            | local_name!("nav")
            | local_name!("p")
            | local_name!("plaintext")
            | local_name!("search")
            | local_name!("section")
            | local_name!("summary")
    )
}

/// The level of a heading element.
pub fn heading_level(name: &LocalName) -> Option<usize> {
    match *name {
        local_name!("h1") => Some(1),
        local_name!("h2") => Some(2),
        local_name!("h3") => Some(3),
        local_name!("h4") => Some(4),
        local_name!("h5") => Some(5),
        local_name!("h6") => Some(6),
        _ => None,
    }
}

/// Start tags that close an open `p` (blocks, as in the spec's simple cases).
pub fn closes_p(name: &LocalName) -> bool {
    is_block(name)
        || heading_level(name).is_some()
        || matches!(
            *name,
            local_name!("blockquote")
                | local_name!("hr")
                | local_name!("ol")
                | local_name!("ul")
                | local_name!("li")
                | local_name!("pre")
                | local_name!("xmp")
                | local_name!("listing")
                | local_name!("table")
        )
}

/// Tags that separate words in plain text.
pub fn separates_words(name: &LocalName) -> bool {
    closes_p(name)
        || matches!(
            *name,
            local_name!("br")
                | local_name!("td")
                | local_name!("th")
                | local_name!("tr")
                | local_name!("img")
        )
}

/// Whether a start tag of `name` switches the tokenizer to raw text.
pub fn switch_is_raw(name: &LocalName) -> bool {
    !matches!(switch(name), TokenSinkResult::Continue)
}

/// Elements whose content is skipped up to their end tag when their start
/// tag is abandoned (`tokens`): raw text (its content is never markup) and
/// the dropped foreign / template content.
pub fn skipped_whole(name: &LocalName) -> bool {
    switch_is_raw(name)
        || matches!(
            *name,
            local_name!("svg") | local_name!("math") | local_name!("template")
        )
}
