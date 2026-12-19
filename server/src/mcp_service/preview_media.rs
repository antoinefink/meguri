// SPDX-License-Identifier: MIT
//! Optional native viewer data. Logical names select metadata rows only; only
//! server-generated immutable blob IDs are ever passed to filesystem APIs.
use super::*;
use crate::{media, mcp_transport::ToolOutput};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::{fs::File, io::Read, sync::LazyLock};

const ENTRIES: usize = 8;
const RAW_BYTES: usize = 2 * 1024 * 1024;

struct Snapshot {
    path: PathBuf,
    _pin: ReadPin,
    files: Vec<(String, media::index::State, File)>,
}
impl Snapshot {
    // Called after reference parsing, with the original publication rechecked.
    fn capture(a: &CollectionAuthority, names: Vec<String>, path: PathBuf, pin: ReadPin) -> Result<Self> {
        a.check()?;
        if a.held.path != path { return Err(Error::new("conflict")); }
        let root = &a.held.root;
        let mut c = storage::inspect(root.database())?;
        let tx = c.transaction()?;
        oauth::check_authority(&tx, &a.original, false)?;
        let mut files = Vec::new();
        let mut total = 0;
        for name in names {
            let Some(state) = media::index::state(&tx, a.original.account_id(), &name)? else { continue; };
            let Some(content) = &state.content else { continue; };
            if content.size > (crate::mcp_transport::MAX_RESPONSE_BYTES / 4 * 3) as u64 { continue; }
            if content.size > (RAW_BYTES - total) as u64 { continue; }
            // Opening is bounded; all reading, digest and format work follows
            // after the publication guard and metadata snapshot are released.
            if let Ok(file) = root.media_blob(a.original.account_id(), &content.blob) {
                total += content.size as usize;
                files.push((name, state, file));
            }
        }
        Ok(Self { path, _pin:pin, files })
    }
    fn read(&mut self) -> Value {
        let mut media = serde_json::Map::new();
        for (name, state, file) in &mut self.files {
            let Some(content) = &state.content else { continue; };
            let mut bytes = Vec::new();
            // Bound even a corrupt file larger than its index entry. Validate
            // exactly the bytes returned, using M8's structural attachment checks.
            if file.take(content.size + 1).read_to_end(&mut bytes).is_err()
                || bytes.len() as u64 != content.size { continue; }
            let Ok(validated) = attachments::Validated::new(bytes) else { continue; };
            if validated.sha1 != content.sha1 || validated.sha256 != content.sha256 { continue; }
            let Some(mime) = validated.preview_mime() else { continue; };
            media.insert(name.clone(), json!({"mime":mime,"data":STANDARD.encode(&validated.bytes)}));
        }
        Value::Object(media)
    }
    fn recheck(&self, a: &CollectionAuthority) -> Result<()> {
        a.check()?;
        if self.path != a.held.path || !a.original.can_preview_media() { return Err(Error::new("conflict")); }
        let mut c = storage::inspect(a.held.root.database())?;
        let tx = c.transaction()?;
        oauth::check_authority(&tx, &a.original, false)?;
        for (name, expected, _) in &self.files {
            if media::index::state(&tx, a.original.account_id(), name)?.as_ref() != Some(expected) {
                return Err(Error::new("conflict"));
            }
        }
        Ok(())
    }
}
impl McpService {
    pub(super) async fn read_with_preview_media(&self, original: oauth::Authority, name: String, arguments: Value) -> Result<ToolOutput> {
        // Media-work precedes the MCP queue and publication. Keep the lease
        // through blocking work/cancellation, so maintenance cannot unlink blobs.
        let barrier = self.service.mcp_publication_barrier(&original).await?;
        let work = barrier.media_work().await;
        let capturing = work.clone();
        let (value, path, pin) = self.execute(original.clone(), false, move |backend,path,a| {
            let _work = capturing;
            let value = backend.read_tool(path,a,&name,arguments)?;
            Ok((value,path.to_owned(),a.held.root.pin_collection(path)?))
        }).await?;
        let parsing = work.clone();
        let (value, names) = self.service.metadata.files(move |_| {
            let _work = parsing;
            let names = references(&value);
            Ok((value,names))
        }).await?;
        let capturing = work.clone();
        let mut snapshot = self.execute(original.clone(), false, move |_,_,a| {
            let _work = capturing;
            Snapshot::capture(a,names,path,pin)
        }).await?;
        let (snapshot, media, work) = self.service.metadata.files(move |_| {
            let media = snapshot.read();
            Ok((snapshot,media,work))
        }).await?;
        self.service.pause("mcp_preview_media_before_release").await;
        // The final admission rechecks original authority and epoch, and pins
        // the same publication and media index before releasing the full result.
        self.execute(original, false, move |_,_,a| {
            let _work = work;
            snapshot.recheck(a)?;
            Ok(ToolOutput::Preview { value, media })
        }).await
    }
}

fn decode_entities(text: &str) -> String {
    static ENTITY: LazyLock<regex::Regex> = LazyLock::new(||regex::Regex::new(r"&(?:#[xX][0-9a-fA-F]+|#[0-9]+|[a-zA-Z]+);").expect("preview entities"));
    ENTITY.replace_all(text, |c: &regex::Captures<'_>| match &c[0] {
        "&apos;" => "'".into(),
        entity => htmlescape::decode_html(entity).unwrap_or_else(|_|entity.to_owned()),
    }).into_owned()
}

/// Only current returned examples participate. No CSS, note fields, arbitrary
/// result members, URL resolution, filesystem names or recursive discovery.
fn references(value: &Value) -> Vec<String> {
    static SOUND: LazyLock<regex::Regex> = LazyLock::new(||regex::Regex::new(r"\[sound:([^\]\r\n]+)\]").expect("sound references"));
    static TAG: LazyLock<regex::Regex> = LazyLock::new(||regex::Regex::new(r#"(?is)<!--(?:>|->|.*?(?:-->|$))|<(/?)([a-z][^\t\n\f\r />]*)((?:[\t\n\f\r /](?:[^<>"']|"[^"]*"|'[^']*')*)?)>"#).expect("preview tags"));
    static ACTIVE_END: LazyLock<regex::Regex> = LazyLock::new(||regex::Regex::new(r#"(?is)</(script|style|template|iframe|textarea|title|noscript)(?:[\t\n\f\r /](?:[^<>"']|"[^"]*"|'[^']*')*)?>"#).expect("preview active content end"));
    static ATTR: LazyLock<regex::Regex> = LazyLock::new(||regex::Regex::new(r#"(?is)([^\s=/'"<>]+)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'=<>`]+)))?"#).expect("preview attributes"));
    let mut names = Vec::new();
    let mut add = |name: &str| {
        if names.len() < ENTRIES && media::name(name).is_ok()
            && !name.contains([':', '?', '#']) && !names.iter().any(|n|n == name) {
            names.push(name.to_owned());
        }
    };
    let Some(previews) = value.get("card_previews").and_then(Value::as_array) else { return names; };
    for preview in previews.iter().take(5) {
        for side in ["front", "back"] {
            let Some(text) = preview.get(side).and_then(Value::as_str).filter(|s|s.len() <= 16 * 1024) else { continue; };
            let mut offset = 0;
            while let Some(tag) = TAG.captures(&text[offset..]) {
                let matched = tag.get(0).expect("preview tag match");
                let span = &text[offset..offset + matched.start()];
                let decoded = decode_entities(span);
                for sound in SOUND.captures_iter(&decoded) { add(&sound[1]); }
                offset += matched.end();
                let Some(kind) = tag.get(2) else { continue; };
                if !tag[1].is_empty() { continue; }
                if ["script", "style", "template", "iframe", "textarea", "title", "noscript"]
                    .iter().any(|name|kind.as_str().eq_ignore_ascii_case(name)) {
                    // Omitted bodies are not markup or reference-bearing text.
                    // An unclosed body consumes the remainder of this side.
                    offset = ACTIVE_END.captures_iter(&text[offset..])
                        .find(|end|end[1].eq_ignore_ascii_case(kind.as_str()))
                        .map_or(text.len(), |end|offset + end.get(0).expect("active content end match").end());
                    continue;
                }
                if !kind.as_str().eq_ignore_ascii_case("img") && !kind.as_str().eq_ignore_ascii_case("audio") { continue; }
                for attr in ATTR.captures_iter(&tag[3]) {
                    if attr[1].eq_ignore_ascii_case("src") {
                        if let Some(src) = attr.get(2).or_else(||attr.get(3)).or_else(||attr.get(4)) {
                            let decoded = decode_entities(src.as_str());
                            add(&decoded);
                        }
                        break;
                    }
                }
            }
            let span = &text[offset..];
            let decoded = decode_entities(span);
            for sound in SOUND.captures_iter(&decoded) { add(&sound[1]); }
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_finite_front_back_references_are_selected() {
        let value = json!({"fields":{"Front":"[sound:private.wav]"},"card_previews":[{
            "front":r#"[sound:a.wav]<IMG data-src="ignore.gif" src='A&amp;B.gif'><audio src=clip.ogg></audio><img src=https://example.test/a><img src="../private"><img src="a/b"><img src="data:image/png;base64,abc"><!-- <img src="hidden"> -->"#,
            "back":"[sound:a.wav]<img src=plain.gif>","css":"url(css.gif)"}]});
        assert_eq!(references(&value),["a.wav","A&B.gif","clip.ogg","plain.gif"]);
        let value = json!({"card_previews":[{"front":(0..50).map(|i|format!("[sound:{i}.wav]")).collect::<String>()}]});
        assert_eq!(references(&value).len(),ENTRIES);
    }
    #[test]
    fn sounds_are_selected_only_from_text_between_tags() {
        let value = json!({"card_previews":[{
            "front":r#"<!-- [sound:comment.wav] <img src=comment.gif> -->
                <div title="[sound:attribute.wav]" data-note='[sound:other.wav]'>[sound:A&amp;B.wav]</div>
                <img alt=[sound:alt.wav] src=visible.gif>[sound:after&#46;wav]
                <audio title='[sound:title.wav]' src='clip&amp;one.ogg'></audio>
                <!-->[sound:abrupt.wav]<!---><img src=abrupt.gif>"#,
            "back":"[sound:A&amp;B.wav]<!-- [sound:unfinished.wav]"}]});
        assert_eq!(references(&value),["A&B.wav","visible.gif","after.wav","clip&one.ogg","abrupt.wav","abrupt.gif"]);
    }
    #[test]
    fn text_and_source_entities_are_decoded_exactly_once() {
        let value = json!({"card_previews":[{
            "front":r#"<!-- &#91;sound:comment.wav&#93; -->
                <div title="&#91;sound:attribute.wav&#93;">Tom & Jerry &unknown; &#91;sound:A&amp;B.wav&#93;</div>
                <script>&#91;sound:hidden.wav&#93;</script>
                <img src="image & &unknown; &amp;amp;&apos;.gif"><audio src="clip & &unknown; &amp;amp;&apos;.ogg"></audio>
                &amp;#91;sound:still-encoded.wav&amp;#93;"#,
            "back":"Tom & Jerry &unknown; &#91;sound:once&amp;amp;.wav&#93;"}]});
        assert_eq!(references(&value),["A&B.wav","image & &unknown; &amp;'.gif","clip & &unknown; &amp;'.ogg","once&amp;.wav"]);
    }
    #[test]
    fn active_content_bodies_are_ignored() {
        let value = json!({"card_previews":[{
            "front":r#"[sound:first.wav]<ScRiPt title='[sound:attribute.wav]'>
                [sound:script.wav] <img src=script.gif> <style>[sound:nested.wav]</style>
                </sCrIpT><img src=visible.gif><STYLE>[sound:style.wav]<audio src=style.ogg></STYLE>
                [sound:last.wav]<script>[sound:unfinished.wav]<img src=unfinished.gif>"#,
            "back":"<style>[sound:unfinished-style.wav]<img src=unfinished-style.gif>"}]});
        assert_eq!(references(&value),["first.wav","visible.gif","last.wav"]);
        for kind in ["template", "iframe", "textarea", "title", "noscript"] {
            let value = json!({"card_previews":[{
                "front":format!("<{kind}>[sound:hidden.wav]<img src=hidden.gif></{kind}><img src=visible.gif>"),
                "back":format!("<{kind}>[sound:unfinished.wav]<img src=unfinished.gif>")}]});
            assert_eq!(references(&value),["visible.gif"],"{kind}");
        }
        for kind in ["img_box", "img.box", "script_note", "script.note"] {
            let value = json!({"card_previews":[{
                "front":format!("<{kind} src=hidden.gif>[sound:visible.wav]</{kind}><img src=visible.gif>")}]});
            assert_eq!(references(&value),["visible.wav","visible.gif"],"{kind}");
        }
    }
}
