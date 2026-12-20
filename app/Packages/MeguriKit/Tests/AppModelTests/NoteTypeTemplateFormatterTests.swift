@testable import AppModel
import Foundation
import Testing

/// The template editor's Format command: card template HTML and note type CSS.
@Suite struct NoteTypeTemplateFormatterTests {
    /// Every HTML input below, for the idempotence and content checks.
    static let htmlInputs = [
        #"<div class="front"><div class=word>{{Word}}</div>{{#Audio}}<div>{{Audio}}</div>{{/Audio}}<span>{{Hint}}</span></div>"#,
        "{{FrontSide}}\n\n<hr id=answer>\n\n{{Back}}",
        "{{FrontSide}}<hr id=answer>{{Back}}",
        "<div>a</div>\n\n\n\n<div>b</div>",
        "<div>a</div>\n<div>b</div>",
        "{{#A}}<div>{{#B}}<p>x</p>{{/B}}{{^B}}<p>none</p>{{/B}}</div>{{/A}}",
        "<span>{{#Hint}}{{Hint}}{{/Hint}}</span>",
        "a {{#X}}b{{/X}} c",
        "<div class=hint>{{#Hint}}{{hint:Hint}}{{/Hint}}</div>",
        "<div>{{Front}}</div>{{#Back}}{{Back}}{{/Back}}",
        Self.rawInput,
        #"<div><img src="a.png"><br/>{{Front}}<input type=text /></div><hr/><source src=x>"#,
        #"<div title="a > b" data-x='<p>'><p>x</p></div>"#,
        "a < b <div>c</div>",
        "1 <2 and {{ no close",
        "</div><div>a</span></div></p>",
        "<div><p>a<p>b</div>",
        "<div>\n\n  <div>a</div>\n\n\n  <div>b</div>\n\n</div>\n\n<div>c</div>",
        "<div><p>a</p></div>\n\n",
        "<div class=\"front\">\n  Some text\n  {{Field}}\n</div>",
        "<div>a\nb</div>",
        #"<HR ID=answer><div class="{{Tags}}"><span>{{text:Front}}</span></div>"#,
        "  <ul>\r\n<li>{{cloze:Text}}</li>\r\n<li>{{type:Back}}</li></ul>\r\n",
        "<div>\u{00A0}{{Front}}\u{00A0}</div><div> 日本語 {{Back}} </div>",
        "{{/Stray}}<div>{{#Open}}<p>x</p></div>{{/Open}}",
    ]

    static let rawInput = "<div><pre>  a\n    b  </pre><script>\n  if (a < b) { x(); }\n</script><style>.x{color:red}</style>"
        + "<!--  keep\n   me  --><textarea>  t  </textarea><svg viewBox=\"0 0 1 1\">\n<path d=\"M0 0\"/>\n</svg></div>"

    /// Every CSS input below, for the idempotence and content checks.
    static let cssInputs = [
        ".card{font-family:arial;font-size:20px;text-align:center}\n@media (max-width:600px){.card{font-size:16px}}",
        "/* Card */\n.card{color:red;/* inside */font-size:20px /* px */}\n/* end */",
        #".a::before{content:"{;}";font-family:'A  B'}"#,
        #".b{background:url(data:image/png;base64,AA==) no-repeat;mask:url( "a  b.svg" )}"#,
        #"@import url("x.css");@font-face{font-family:Foo;src:url(foo.woff2)}"#
            + "@media (max-width:600px) and (prefers-color-scheme:dark){.card{font-size:16px}.night_mode .card{color:white}}",
        ".a{color:red!important;margin:0  !  IMPORTANT}",
        ".a{color:red}",
        "h1,h2 ,  h3>p{margin:0}",
        ":is(a,b) , c{}",
        ".a\n  .b   >  .c {\n  font-family :  \"Hiragino  Sans\" ,  serif ;;\n}",
        ".a{b:c}\n",
        "@import url(a.css)",
        ".a{color:red}}",
        ".a{color:red",
        ".a{content:\"x}",
        "/* open",
    ]

    /// The text with whitespace (and, for CSS, semicolons) removed.
    static func content(_ text: String, ignoring extra: Set<Character> = []) -> String {
        String(text.filter { !$0.isWhitespace && !extra.contains($0) })
    }

    // MARK: HTML

    @Test func formatsNestedBlocksAndSections() {
        let input = #"<div class="front"><div class=word>{{Word}}</div>{{#Audio}}<div>{{Audio}}</div>{{/Audio}}<span>{{Hint}}</span></div>"#
        #expect(NoteTypeTemplateFormatter.html(input) == """
        <div class="front">
          <div class=word>{{Word}}</div>
          {{#Audio}}
            <div>{{Audio}}</div>
          {{/Audio}}
          <span>{{Hint}}</span>
        </div>
        """)
    }

    @Test func putsTheAnswerRuleOnItsOwnLineAndKeepsTopLevelBlankLinesSingly() {
        let spaced = "{{FrontSide}}\n\n<hr id=answer>\n\n{{Back}}"
        #expect(NoteTypeTemplateFormatter.html(spaced) == spaced)
        #expect(NoteTypeTemplateFormatter.html("{{FrontSide}}<hr id=answer>{{Back}}") == "{{FrontSide}}\n<hr id=answer>\n{{Back}}")
        #expect(NoteTypeTemplateFormatter.html("<div>a</div>\n\n\n\n<div>b</div>") == "<div>a</div>\n\n<div>b</div>")
        #expect(NoteTypeTemplateFormatter.html("<div>a</div>\n<div>b</div>") == "<div>a</div>\n<div>b</div>")
    }

    @Test func dropsBlankLinesInsideBlocks() {
        let input = "<div>\n\n  <div>a</div>\n\n\n  <div>b</div>\n\n</div>\n\n<div>c</div>"
        #expect(NoteTypeTemplateFormatter.html(input) == "<div>\n  <div>a</div>\n  <div>b</div>\n</div>\n\n<div>c</div>")
    }

    @Test func indentsNestedSections() {
        let input = "{{#A}}<div>{{#B}}<p>x</p>{{/B}}{{^B}}<p>none</p>{{/B}}</div>{{/A}}"
        #expect(NoteTypeTemplateFormatter.html(input) == """
        {{#A}}
          <div>
            {{#B}}
              <p>x</p>
            {{/B}}
            {{^B}}
              <p>none</p>
            {{/B}}
          </div>
        {{/A}}
        """)
    }

    @Test func leavesInlineSectionsAsWritten() {
        for input in ["<span>{{#Hint}}{{Hint}}{{/Hint}}</span>", "a {{#X}}b{{/X}} c", "<div class=hint>{{#Hint}}{{hint:Hint}}{{/Hint}}</div>"] {
            #expect(NoteTypeTemplateFormatter.html(input) == input)
        }
        #expect(NoteTypeTemplateFormatter.html("<div>{{Front}}</div>{{#Back}}{{Back}}{{/Back}}") == "<div>{{Front}}</div>\n{{#Back}}{{Back}}{{/Back}}")
    }

    @Test func keepsRawElementsAndCommentsByteForByte() {
        let output = NoteTypeTemplateFormatter.html(Self.rawInput)
        #expect(output == """
        <div>
          <pre>  a
            b  </pre>
          <script>
          if (a < b) { x(); }
        </script>
          <style>.x{color:red}</style>
          <!--  keep
           me  -->
          <textarea>  t  </textarea>
          <svg viewBox="0 0 1 1">
        <path d="M0 0"/>
        </svg>
        </div>
        """)
        for chunk in ["<pre>  a\n    b  </pre>", "<script>\n  if (a < b) { x(); }\n</script>", "<style>.x{color:red}</style>",
                      "<!--  keep\n   me  -->", "<textarea>  t  </textarea>", "<svg viewBox=\"0 0 1 1\">\n<path d=\"M0 0\"/>\n</svg>"] {
            #expect(output.contains(chunk))
        }
    }

    @Test func keepsVoidAndSelfClosingTagsAsWritten() {
        let input = #"<div><img src="a.png"><br/>{{Front}}<input type=text /></div><hr/><source src=x>"#
        #expect(NoteTypeTemplateFormatter.html(input) == "<div><img src=\"a.png\"><br/>{{Front}}<input type=text /></div>\n<hr/>\n<source src=x>")
        #expect(NoteTypeTemplateFormatter.html(#"<HR ID=answer><div class="{{Tags}}"><span>{{text:Front}}</span></div>"#)
            == "<HR ID=answer>\n<div class=\"{{Tags}}\"><span>{{text:Front}}</span></div>")
    }

    @Test func keepsWhitespaceThatShowsAsWritten() {
        // A close tag inside a quoted value does not end pre; its content stays byte for byte.
        let pre = #"<div><pre><span title="</pre>">a  b</span></pre></div>"#
        #expect(NoteTypeTemplateFormatter.html(pre) == "<div>\n  <pre><span title=\"</pre>\">a  b</span></pre>\n</div>")
        // An element whose style sets white-space keeps its spaces.
        let wrap = #"<section><div style="white-space:pre-wrap">  X  </div></section>"#
        #expect(NoteTypeTemplateFormatter.html(wrap) == "<section>\n  <div style=\"white-space:pre-wrap\">  X  </div>\n</section>")
        // Nested svg elements end at their own close tag.
        let svg = "<div><svg><svg><rect/></svg>  <g/></svg></div>"
        #expect(NoteTypeTemplateFormatter.html(svg) == "<div>\n  <svg><svg><rect/></svg>  <g/></svg>\n</div>")
    }

    @Test func leavesStylingWithEscapesOrBracedCustomPropertiesAsWritten() {
        for input in [".card{font-family:Font\\ ;color:red}", ".\\61  b{color:red}", ".card{font-family:Font\\!important}",
                      ".card{--x:{a:b};color:red}"] {
            #expect(NoteTypeTemplateFormatter.css(input) == input)
        }
        // An escape inside a string is the string's own: the rule still formats.
        #expect(NoteTypeTemplateFormatter.css(#".a::before{content:"\201C"}"#) == ".a::before {\n  content: \"\\201C\";\n}")
    }

    @Test func aSlashEndingAnUnquotedValueDoesNotCloseTheTag() {
        // The link closes with its own tag; only a slash after a space, a quote or the name self-closes.
        #expect(NoteTypeTemplateFormatter.html(#"<div><a href=https://x.example/>{{Source}}</a></div>"#)
            == #"<div><a href=https://x.example/>{{Source}}</a></div>"#)
        #expect(NoteTypeTemplateFormatter.html(#"<section><div data-path=a/b/>{{Front}}</div><p>x</p></section>"#) == """
        <section>
          <div data-path=a/b/>{{Front}}</div>
          <p>x</p>
        </section>
        """)
    }

    @Test func readsGreaterThanInQuotedAttributesAsText() {
        #expect(NoteTypeTemplateFormatter.html(#"<div title="a > b" data-x='<p>'><p>x</p></div>"#) == """
        <div title="a > b" data-x='<p>'>
          <p>x</p>
        </div>
        """)
    }

    @Test func readsALessThanThatStartsNoTagAsText() {
        #expect(NoteTypeTemplateFormatter.html("a < b <div>c</div>") == "a < b\n<div>c</div>")
        #expect(NoteTypeTemplateFormatter.html("1 <2 and {{ no close") == "1 <2 and {{ no close")
    }

    @Test func keepsUnbalancedTagsInPlace() {
        #expect(NoteTypeTemplateFormatter.html("</div><div>a</span></div></p>") == "</div>\n<div>a</span></div>\n</p>")
        #expect(NoteTypeTemplateFormatter.html("<div><p>a<p>b</div>") == "<div>\n  <p>\n  a\n  <p>\n  b\n</div>")
        #expect(NoteTypeTemplateFormatter.html("{{/Stray}}<div>{{#Open}}<p>x</p></div>{{/Open}}")
            == "{{/Stray}}\n<div>\n  {{#Open}}\n  <p>x</p>\n</div>\n{{/Open}}")
    }

    @Test func givesMultiLineInlineContentItsOwnLines() {
        let laidOut = "<div class=\"front\">\n  Plain words\n  {{Field}}\n</div>"
        #expect(NoteTypeTemplateFormatter.html(laidOut) == laidOut)
        #expect(NoteTypeTemplateFormatter.html("<div>a\nb</div>") == "<div>\n  a\nb\n</div>")
    }

    @Test func treatsOnlyASCIIWhitespaceAsWhitespace() {
        let input = "<div>\u{00A0}{{Front}}\u{00A0}</div><div> 日本語 {{Back}} </div>"
        #expect(NoteTypeTemplateFormatter.html(input) == "<div>\u{00A0}{{Front}}\u{00A0}</div>\n<div>日本語 {{Back}}</div>")
    }

    @Test func endsWithANewlineOnlyWhenTheInputDid() {
        #expect(NoteTypeTemplateFormatter.html("<div><p>a</p></div>\n\n") == "<div>\n  <p>a</p>\n</div>\n")
        #expect(NoteTypeTemplateFormatter.html("<div><p>a</p></div>") == "<div>\n  <p>a</p>\n</div>")
        #expect(NoteTypeTemplateFormatter.html("  <ul>\r\n<li>{{cloze:Text}}</li>\r\n<li>{{type:Back}}</li></ul>\r\n")
            == "<ul>\n  <li>{{cloze:Text}}</li>\n  <li>{{type:Back}}</li>\n</ul>\n")
    }

    @Test func returnsEmptyAndUnterminatedInputUnchanged() {
        for input in ["", "  \n ", "<div><!-- open", "<script>var a = 1;\n", "<div>{{Front}}<pre>x"] {
            #expect(NoteTypeTemplateFormatter.html(input) == input)
        }
    }

    @Test func htmlIsIdempotentAndChangesOnlyWhitespace() {
        for input in Self.htmlInputs {
            let once = NoteTypeTemplateFormatter.html(input)
            #expect(NoteTypeTemplateFormatter.html(once) == once, "not idempotent: \(input.debugDescription)")
            #expect(Self.content(once) == Self.content(input), "content changed: \(input.debugDescription)")
        }
    }

    // MARK: CSS

    @Test func formatsRulesAndMediaQueries() {
        let input = ".card{font-family:arial;font-size:20px;text-align:center}\n@media (max-width:600px){.card{font-size:16px}}"
        #expect(NoteTypeTemplateFormatter.css(input) == """
        .card {
          font-family: arial;
          font-size: 20px;
          text-align: center;
        }

        @media (max-width:600px) {
          .card {
            font-size: 16px;
          }
        }
        """)
    }

    @Test func putsCommentsOnTheirOwnLinesButKeepsThemInValues() {
        #expect(NoteTypeTemplateFormatter.css("/* Card */\n.card{color:red;/* inside */font-size:20px /* px */}\n/* end */") == """
        /* Card */
        .card {
          color: red;
          /* inside */
          font-size: 20px /* px */;
        }

        /* end */
        """)
    }

    @Test func readsAnEscapedLineBreakInAStringAsPartOfIt() {
        // A backslash before CRLF continues the string; the rule still formats.
        let input = ".a{content:\"x\\\r\ny\";color:red}"
        #expect(NoteTypeTemplateFormatter.css(input) == ".a {\n  content: \"x\\\r\ny\";\n  color: red;\n}")
    }

    @Test func readsBracesAndSemicolonsInStringsAndURLsAsText() {
        #expect(NoteTypeTemplateFormatter.css(#".a::before{content:"{;}";font-family:'A  B'}"#) == """
        .a::before {
          content: "{;}";
          font-family: 'A  B';
        }
        """)
        #expect(NoteTypeTemplateFormatter.css(#".b{background:url(data:image/png;base64,AA==) no-repeat;mask:url( "a  b.svg" )}"#) == """
        .b {
          background: url(data:image/png;base64,AA==) no-repeat;
          mask: url( "a  b.svg" );
        }
        """)
    }

    @Test func nestsAtRulesAndKeepsStatementsOnOneLine() {
        let input = #"@import url("x.css");@font-face{font-family:Foo;src:url(foo.woff2)}"#
            + "@media (max-width:600px) and (prefers-color-scheme:dark){.card{font-size:16px}.night_mode .card{color:white}}"
        #expect(NoteTypeTemplateFormatter.css(input) == """
        @import url("x.css");

        @font-face {
          font-family: Foo;
          src: url(foo.woff2);
        }

        @media (max-width:600px) and (prefers-color-scheme:dark) {
          .card {
            font-size: 16px;
          }

          .night_mode .card {
            color: white;
          }
        }
        """)
        #expect(NoteTypeTemplateFormatter.css("@import url(a.css)") == "@import url(a.css)")
    }

    @Test func writesImportantAfterOneSpace() {
        #expect(NoteTypeTemplateFormatter.css(".a{color:red!important;margin:0  !  IMPORTANT}") == """
        .a {
          color: red !important;
          margin: 0 !IMPORTANT;
        }
        """)
    }

    @Test func addsTheMissingFinalSemicolon() {
        #expect(NoteTypeTemplateFormatter.css(".a{color:red}") == ".a {\n  color: red;\n}")
    }

    @Test func collapsesWhitespaceInSelectorsAndValues() {
        #expect(NoteTypeTemplateFormatter.css("h1,h2 ,  h3>p{margin:0}") == "h1, h2, h3>p {\n  margin: 0;\n}")
        #expect(NoteTypeTemplateFormatter.css(":is(a,b) , c{}") == ":is(a,b), c {\n}")
        #expect(NoteTypeTemplateFormatter.css(".a\n  .b   >  .c {\n  font-family :  \"Hiragino  Sans\" ,  serif ;;\n}")
            == ".a .b > .c {\n  font-family: \"Hiragino  Sans\" , serif;\n}")
    }

    @Test func returnsUnbalancedAndEmptyCSSUnchanged() {
        for input in [".a{color:red}}", ".a{color:red", ".a{content:\"x}", "/* open", "", " \n\t"] {
            #expect(NoteTypeTemplateFormatter.css(input) == input)
        }
    }

    @Test func cssEndsWithANewlineOnlyWhenTheInputDid() {
        #expect(NoteTypeTemplateFormatter.css(".a{b:c}\n") == ".a {\n  b: c;\n}\n")
        #expect(NoteTypeTemplateFormatter.css(".a{b:c}") == ".a {\n  b: c;\n}")
    }

    @Test func cssIsIdempotentAndChangesOnlyWhitespaceAndSemicolons() {
        for input in Self.cssInputs {
            let once = NoteTypeTemplateFormatter.css(input)
            #expect(NoteTypeTemplateFormatter.css(once) == once, "not idempotent: \(input.debugDescription)")
            #expect(Self.content(once, ignoring: [";"]) == Self.content(input, ignoring: [";"]), "content changed: \(input.debugDescription)")
        }
    }
}
