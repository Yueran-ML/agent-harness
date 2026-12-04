//! XML from outside, parsed: the one place of this crate that does.

use columbina_model::xml::check;

/// The tree of `text`, which is parsed only where [`check`] lets it be. `too_much` makes an
/// error of why it does not, and `no_xml` one of why the text is not XML. The text may have a
/// DOCTYPE, as every FCPXML has one.
pub(crate) fn parsed<E>(
    text: &str,
    too_much: impl FnOnce(String) -> E,
    no_xml: impl FnOnce(String) -> E,
) -> Result<roxmltree::Document<'_>, E> {
    check(text).map_err(|refused| too_much(refused.to_string()))?;
    let options = roxmltree::ParsingOptions {
        allow_dtd: true,
        ..roxmltree::ParsingOptions::default()
    };
    roxmltree::Document::parse_with_options(text, options)
        .map_err(|error| no_xml(error.to_string()))
}

#[cfg(test)]
mod tests {
    use columbina_model::xml::DEEPEST;

    use super::*;

    /// Why a text has no tree.
    #[derive(Debug, PartialEq)]
    enum Why {
        TooMuch(String),
        NoXml(String),
    }

    /// How many elements of `text` lie within one another, at the most.
    fn depth(text: &str) -> Result<usize, Why> {
        let document = parsed(text, Why::TooMuch, Why::NoXml)?;
        let deepest = document
            .descendants()
            .filter(roxmltree::Node::is_element)
            .map(|node| node.ancestors().filter(roxmltree::Node::is_element).count())
            .max();
        Ok(deepest.unwrap_or(0))
    }

    /// What comes before the elements of a text, what opens each, and what closes it.
    type Written = (&'static str, &'static str, &'static str);

    /// Each is taken by roxmltree down to the last element that it may nest, with its tree as
    /// deep as the text was counted to be, and refused with one more: whatever of its markup
    /// looks like a tag and is none. (To parse one takes three quarters of the stack of the
    /// thread of a test, in a debug build.)
    #[test]
    fn the_elements_that_are_counted_are_those_that_the_parser_nests() {
        let written: [Written; 12] = [
            ("", "<a>", "</a>"),
            (
                "\u{feff}<?xml version=\"1.0\" encoding=\"UTF-8\"?>\r\n<!DOCTYPE a>\r\n",
                "<a b = \"c\"\n>",
                "</a >\n",
            ),
            ("<?xml version='1.0?>' ?> <!-- <a> -->", "<a>b", "</a>"),
            ("<!DOCTYPE a SYSTEM '><!--'>", "<a b='/'>", "</a>"),
            (
                "<!DOCTYPE a PUBLIC \"[\" '>\"<!--' >",
                "<a b=\"/>\">",
                "</a>",
            ),
            ("<?a <a>?><!--><a>-->", "<a b='\"/>' c=\"'/>\">", "</a>"),
            ("", "<a><!--</a>-->", "<!--<a>--></a>"),
            ("", "<a><!---></a>-->", "</a>"),
            ("", "<a><!--></a>-->", "<!----></a>"),
            ("", "<a><![CDATA[</a>]]>", "<![CDATA[<a>]]></a>"),
            ("", "<a><![CDATA[]]]]>/>", "&lt;a></a>"),
            ("", "<a><?b </a>?>", "<?b?></a>"),
        ];
        let deep = "it has more than 256 elements within one another";
        for (before, open, close) in written {
            let nested =
                |times: usize| format!("{before}{}{}", open.repeat(times), close.repeat(times));
            assert_eq!(depth(&nested(DEEPEST)), Ok(DEEPEST), "{before}{open}");
            assert_eq!(
                depth(&nested(DEEPEST + 1)),
                Err(Why::TooMuch(deep.to_owned())),
                "{before}{open}"
            );
        }
        // An empty element is one more, though nothing is read within it.
        let holding = |times: usize| format!("{}<b/>{}", "<a>".repeat(times), "</a>".repeat(times));
        assert_eq!(depth(&holding(DEEPEST - 1)), Ok(DEEPEST));
        assert!(matches!(depth(&holding(DEEPEST)), Err(Why::TooMuch(_))));
    }

    #[test]
    fn what_is_not_xml_is_told_apart_from_what_is_too_much() {
        for text in ["", "not a file", "<a>", "<a b='<'/>", "<a/><b/>", "</a>"] {
            assert!(matches!(depth(text), Err(Why::NoXml(_))), "{text}");
        }
        let declared = "<!DOCTYPE a [<!ENTITY b \"c\">]><a>&b;</a>";
        assert!(matches!(depth(declared), Err(Why::TooMuch(_))));
        // What only says so declares nothing.
        let said = "<!--<!ENTITY b--><a b='&lt;!ENTITY b>'><![CDATA[<!ENTITY b>]]></a>";
        assert_eq!(depth(said), Ok(1));
    }
}
