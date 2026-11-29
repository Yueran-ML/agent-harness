//! What a text of XML from outside is held to before it is parsed, wherever the engine reads one
//! (`crates/interchange`, and the database of Lensfun in `crates/media`).
//!
//! The engine parses XML with `roxmltree` 0.20, which is made for texts that mean no harm:
//!
//! - It reads an element within another by calling itself, however deep they nest. A text of
//!   ten kilobytes may overflow the stack, and that ends the engine: it is no panic.
//! - It writes out an entity that a text declares wherever the text names it. A text of a
//!   megabyte fills the memory.
//! - It goes through the attributes of an element again for each of them, through the
//!   namespaces in force again for each element that declares one, and through the text
//!   before a piece of CDATA again for each piece. A text of a few megabytes may take hours.
//! - It makes room for a node for each `<` and for an attribute for each `=`, some 80 bytes
//!   for either, before it reads anything.
//!
//! [`check`] refuses such a text before any of it is parsed. It goes through the text twice,
//! first to count what room is made for and then to follow the markup, each time from its
//! start to its end, and keeps nothing of it but counts.
//!
//! # Why nothing escapes it
//!
//! [`check`] finds the markup of a text where the tokenizer of `roxmltree` finds it. A comment
//! ends at the first `-->` after its `<!--`, CDATA at the first `]]>` after its `<![CDATA[`,
//! and an instruction at the first `?>` after its `<?`. A tag and a DOCTYPE end at the first
//! `>` that is in none of their values, which are in quotes, and a tag is that of an empty
//! element where a `/` stands right before that `>`. (The XML declaration is taken for an
//! instruction. A `?>` within a value of it does not end it for `roxmltree`, but no `<` may
//! be in such a value, so that the next markup is the same.)
//!
//! So both find the same tags for as far as `roxmltree` reads a text. It stops at the first
//! thing that is not XML, and what [`check`] makes of the rest is of no account. A `<!` that
//! begins none of these is refused, and so is a DOCTYPE with brackets, the one place where
//! entities are declared.

/// The most bytes of a text. What the engine writes itself is well within it: by what a film
/// of 8000 clips takes, the FCPXML of one of 20 000 comes to some 400 MB, nearly all of it the
/// comment that carries the timeline as the studio keeps it.
pub const LONGEST: usize = 1 << 30;

/// The most `<` and `=` of a text, wherever they are, for each of which `roxmltree` makes
/// room. About one byte in twenty of what Final Cut Pro writes is one of the two, so that it
/// may write some 300 MB.
pub const MARKS: usize = 1 << 24;

/// The most elements within one another, the outermost and the innermost counted. `roxmltree`
/// takes some 6 KB of the stack for each in a debug build, and 1 KB in a release build, of the
/// 2 MiB that a thread has.
pub const DEEPEST: usize = 256;

/// The most attributes of an element, the most namespaces that a text declares, and the most
/// pieces of CDATA with no other markup between them.
pub const MOST: usize = 256;

/// Why a text is not parsed, or is read no further.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Refused {
    /// It has too much of something.
    #[error("it has more than {most} {what}")]
    TooMuch {
        /// How much of it there may be.
        most: usize,
        /// What there is too much of.
        what: &'static str,
    },
    /// It declares entities, or something else that belongs in a DTD.
    #[error("it declares entities, or something else that belongs in a DTD")]
    Declares,
}

/// Refuse `count` of `what`, of which there may be `most`.
///
/// # Errors
/// There is more of it.
pub fn at_most(count: usize, most: usize, what: &'static str) -> Result<(), Refused> {
    if count > most {
        return Err(Refused::TooMuch { most, what });
    }
    Ok(())
}

/// Whether `text` may be parsed (see the module). One that may is not XML for that: whether it
/// is, the parser says.
///
/// # Errors
/// There is too much of something in it ([`LONGEST`], [`MARKS`], [`DEEPEST`], [`MOST`]), or it
/// declares something.
pub fn check(text: &str) -> Result<(), Refused> {
    check_size(text, LONGEST, MARKS)?;
    check_markup(text)
}

/// Refuse `text` where it has more than `longest` bytes, or more than `marks` of `<` and `=`.
fn check_size(text: &str, longest: usize, marks: usize) -> Result<(), Refused> {
    at_most(text.len(), longest, "bytes")?;
    let found = text.bytes().filter(|byte| matches!(byte, b'<' | b'='));
    at_most(found.count(), marks, "tags and attributes")
}

/// Follow the markup of `text`, and refuse it at the first of which there is too much, or that
/// declares something.
fn check_markup(text: &str) -> Result<(), Refused> {
    // The elements that are open, the namespaces that were declared so far, and the pieces of
    // CDATA since any other markup.
    let (mut open, mut namespaces, mut pieces) = (0_usize, 0_usize, 0_usize);
    let mut rest = text;
    while let Some(at) = rest.find('<') {
        rest = &rest[at + 1..];
        if let Some(data) = rest.strip_prefix("![CDATA[") {
            pieces += 1;
            at_most(pieces, MOST, "pieces of CDATA in a row")?;
            rest = after(data, "]]>");
            continue;
        }
        pieces = 0;
        if let Some(comment) = rest.strip_prefix("!--") {
            rest = after(comment, "-->");
        } else if let Some(instruction) = rest.strip_prefix('?') {
            rest = after(instruction, "?>");
        } else if let Some(doctype) = rest.strip_prefix("!DOCTYPE") {
            (_, rest) = ended(doctype, |_| Ok(()))?;
        } else if rest.starts_with('!') {
            return Err(Refused::Declares);
        } else if let Some(name) = rest.strip_prefix('/') {
            open = open.saturating_sub(1);
            rest = after(name, ">");
        } else {
            open += 1;
            at_most(open, DEEPEST, "elements within one another")?;
            let mut attributes = 0_usize;
            let (last, next) = ended(rest, |name| {
                if name.contains("xmlns") {
                    namespaces += 1;
                    at_most(namespaces, MOST, "namespaces")?;
                }
                attributes += 1;
                at_most(attributes, MOST, "attributes on one element")
            })?;
            // The tag of an empty element closes it.
            if last.ends_with('/') {
                open -= 1;
            }
            rest = next;
        }
    }
    Ok(())
}

/// What follows the first `end` of `text`: nothing, where there is none.
fn after<'t>(text: &'t str, end: &str) -> &'t str {
    text.split_once(end).map_or("", |(_, rest)| rest)
}

/// What stands right before the `>` that ends a tag or a DOCTYPE, as far back as its last
/// value, and what follows that `>`: nothing and nothing, where it does not end. `text` is
/// what follows its name or its `<`. `value` is told what stands before each of its values,
/// and may refuse it. Brackets outside its values are refused: they are those of a DOCTYPE
/// that declares something, and no tag of XML has them.
fn ended<'t>(
    mut text: &'t str,
    mut value: impl FnMut(&str) -> Result<(), Refused>,
) -> Result<(&'t str, &'t str), Refused> {
    while let Some(at) = text.find(['>', '[', '"', '\'']) {
        let (before, next) = (&text[..at], &text[at + 1..]);
        match &text[at..=at] {
            ">" => return Ok((before, next)),
            "[" => return Err(Refused::Declares),
            quote => {
                value(before)?;
                text = after(next, quote);
            }
        }
    }
    Ok(("", ""))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// That there is more than `most` of `what`.
    fn too_much(most: usize, what: &'static str) -> Result<(), Refused> {
        Err(Refused::TooMuch { most, what })
    }

    /// `times` elements within one another, each opened by `open` and closed by `close`.
    fn nested(times: usize, open: &str, close: &str) -> String {
        format!("{}{}", open.repeat(times), close.repeat(times))
    }

    #[test]
    fn a_text_is_as_long_and_has_as_many_tags_and_attributes_as_it_may() {
        let text = "<a b=''/>";
        assert_eq!(check_size(text, 9, 2), Ok(()));
        assert_eq!(check_size(text, 8, 2), too_much(8, "bytes"));
        assert_eq!(check_size(text, 9, 1), too_much(1, "tags and attributes"));
        // Those that are no markup count too, as room is made for them all the same.
        let quoted = "<!--<=-->";
        assert_eq!(check_size(quoted, 9, 3), Ok(()));
        let why = check_size(quoted, 9, 2).unwrap_err();
        assert_eq!(
            why.to_string(),
            "it has more than 2 tags and attributes",
            "{why:?}"
        );
    }

    #[test]
    fn elements_nest_so_deep_and_no_deeper_an_empty_one_too() {
        let deep = too_much(DEEPEST, "elements within one another");
        for (open, close) in [("<a>", "</a>"), ("<a:b c = \"d\"\n>\n", "</a:b >")] {
            assert_eq!(check(&nested(DEEPEST, open, close)), Ok(()));
            assert_eq!(check(&nested(DEEPEST + 1, open, close)), deep);
            // Of however many, none closed.
            assert_eq!(check(&open.repeat(100_000)), deep);
        }
        let holding = |times: usize| nested(times, "<a>", "</a>").replacen("></", "><b/></", 1);
        assert_eq!(check(&holding(DEEPEST - 1)), Ok(()));
        assert_eq!(check(&holding(DEEPEST)), deep);
        // However many lie side by side, they are not within one another.
        let beside = "<b/><b c='d' /><b></b>".repeat(1000);
        assert_eq!(check(&format!("<a>{beside}</a>")), Ok(()));
    }

    #[test]
    fn what_looks_like_a_tag_within_other_markup_opens_and_closes_nothing() {
        let deep = too_much(DEEPEST, "elements within one another");
        // Each of these opens an element, with something after it that closes none.
        let opened = [
            "<a b='/'>",
            "<a b=\"/>\">",
            "<a b='\"/>' c=\"'/>\">",
            "<a><!--</a>-->",
            "<a><!---></a>-->",
            "<a><!--></a>-->",
            "<a><![CDATA[</a>]]>",
            "<a><![CDATA[]]]]>",
            "<a><?b </a>?>",
            "<a><b/>",
            "<a>/>",
        ];
        for open in opened {
            assert_eq!(check(&open.repeat(DEEPEST + 1)), deep, "{open}");
        }
        // And each of these opens none.
        let others = [
            "<a/>",
            "<a b='>'/>",
            "<a></a\n>",
            "<!--<a>-->",
            "<!--><a>-->",
            "<![CDATA[<a>]]><!---->",
            "<?b <a>?>",
            "&lt;a>",
        ];
        for other in others {
            assert_eq!(check(&other.repeat(DEEPEST + 1)), Ok(()), "{other}");
        }
    }

    #[test]
    fn a_doctype_ends_where_it_ends_and_declares_nothing() {
        let deep = too_much(DEEPEST, "elements within one another");
        let within = "<a>".repeat(DEEPEST + 1);
        let doctypes = [
            "<!DOCTYPE fcpxml>",
            "\u{feff}<?xml version=\"1.0\" encoding='UTF-8'?>\r\n<!DOCTYPE xmeml>\r\n",
            "<!DOCTYPE lensdatabase SYSTEM \"lensfun-database.dtd\">",
            // In the quotes is what would begin a comment, if the DOCTYPE ended at its first
            // `>`: the comment would hide the rest of the text.
            "<!DOCTYPE a SYSTEM '><!--'>",
            "<!DOCTYPE a PUBLIC \"[\" '>\"<!--' >",
            "<?xml version='1.0?>' ?><!DOCTYPE a>",
        ];
        for doctype in doctypes {
            assert_eq!(check(&format!("{doctype}<a/>")), Ok(()), "{doctype}");
            assert_eq!(check(&format!("{doctype}{within}")), deep, "{doctype}");
        }
        let declared = [
            "<!DOCTYPE a [<!ENTITY b \"c\">]><a>&b;</a>",
            "<!DOCTYPE a SYSTEM 'b' [ <!ELEMENT a ANY> ]><a/>",
            "<!DOCTYPE a []><a/>",
            "<a><!ENTITY b \"c\"></a>",
            "<!ELEMENT a ANY><a/>",
        ];
        for text in declared {
            assert_eq!(check(text), Err(Refused::Declares), "{text}");
        }
        // To say so is not to declare anything.
        let said = "<!--<!ENTITY--><a b='[&lt;!ENTITY]'><![CDATA[<!ENTITY a [b]>]]></a>";
        assert_eq!(check(said), Ok(()));
    }

    #[test]
    fn attributes_namespaces_and_pieces_of_cdata_are_as_many_as_they_may_be() {
        let of = |times: usize, more: &str| format!("<a{}/>", more.repeat(times));
        assert_eq!(check(&of(MOST, " b='='")), Ok(()));
        assert_eq!(
            check(&of(MOST + 1, " b='='")),
            too_much(MOST, "attributes on one element")
        );
        // Those of each element alone.
        assert_eq!(check(&of(MOST, " b=''").repeat(3)), Ok(()));
        // The namespaces of all of them together, and none that a value names.
        let declares = "<a xmlns:b='c' d='xmlns'/>";
        assert_eq!(check(&declares.repeat(MOST)), Ok(()));
        assert_eq!(
            check(&declares.repeat(MOST + 1)),
            too_much(MOST, "namespaces")
        );
        // The pieces in a row, whatever text is between them.
        let piece = "b<![CDATA[c]]>";
        assert_eq!(check(&piece.repeat(MOST)), Ok(()));
        assert_eq!(
            check(&piece.repeat(MOST + 1)),
            too_much(MOST, "pieces of CDATA in a row")
        );
        assert_eq!(
            check(&format!("{}<d/>", piece.repeat(MOST)).repeat(3)),
            Ok(())
        );
    }

    #[test]
    fn a_text_that_ends_within_its_markup_is_left_to_the_parser() {
        for text in [
            "",
            "not a file",
            "<",
            "<a",
            "<a b",
            "<a b='",
            "<a b='>",
            "<!",
            "<!--",
            "<!-->",
            "<![CDATA[",
            "<![CDATA[]]",
            "<?",
            "<?xml",
            "<!DOCTYPE",
            "<!DOCTYPE a 'b",
            "</",
            "</a",
            "</a></a>",
        ] {
            // But for what begins as nothing that is known.
            let wanted = if text == "<!" {
                Err(Refused::Declares)
            } else {
                Ok(())
            };
            assert_eq!(check(text), wanted, "{text}");
        }
    }
}
