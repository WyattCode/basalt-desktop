// Text from the model is always painted as text. Inline images keep their alt text.
mod addresses;
mod inline;
mod source;
use super::{
    select::{Form, Place, Words},
    shell::*,
    *,
};
use basalt_desktop::{
    entry::{Suggestion, suggestion},
    file_links::{FileRef, file, files},
    i18n::t,
};
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use std::{
    cell::{OnceCell, RefCell, RefMut},
    hash::{DefaultHasher, Hash, Hasher},
    ops::Range,
    rc::Rc,
};

pub fn split<'a>(reasoning: &'a str, content: &'a str) -> (&'a str, &'a str, bool) {
    if !reasoning.is_empty() {
        return (reasoning, content, !content.is_empty());
    }
    if let Some(rest) = content.trim_start().strip_prefix("<think>") {
        return match rest.split_once("</think>") {
            Some((thought, body)) => (thought.trim(), body.trim_start(), true),
            None => (rest.trim(), "", false),
        };
    }
    ("", content, true)
}

#[derive(Default)]
struct Format {
    bold: usize,
    italic: usize,
    strike: usize,
    quote: usize,
    lists: Vec<Option<u64>>,
    link: Option<Target>,
    image: usize,
}
/// Where a part of a paragraph leads.
#[derive(Clone, Debug, PartialEq)]
enum Target {
    Web(String),
    /// A name of a file, which leads there if the project has it, and the address where it was written as a link.
    File(FileRef, Option<String>),
}

#[derive(Clone, Default)]
pub(super) struct Paragraph {
    body: String,
    runs: Vec<TextRun>,
    links: Vec<(Range<usize>, Target)>,
    inline_code: Vec<usize>,
    /// How many lists it stands in.
    pub(super) level: usize,
    heading: usize,
    /// It is in the head of a table.
    head: bool,
    quote: bool,
    /// The marker in front of the item's text, if this paragraph opens a list item.
    pub(super) indent: Option<String>,
    /// The parts of the body that the source writes another way.
    written: Vec<(Range<usize>, String)>,
}
impl Paragraph {
    fn add(&mut self, s: &str, fmt: &Format, code: bool) {
        if s.is_empty() {
            return;
        }
        let start = self.body.len();
        self.body.push_str(s);
        let mut face = font(if code { "Geist Mono" } else { "Geist" });
        if fmt.bold > 0 {
            face.weight = FontWeight::SEMIBOLD;
            if !code {
                // not every system draws Geist in its other weights
                face.family = "BasaltSemibold".into()
            }
        }
        if fmt.italic > 0 {
            face.style = FontStyle::Italic
        }
        self.quote = fmt.quote > 0;
        self.level = fmt.lists.len();
        let color = if let Some(link) = &fmt.link {
            self.links.push((start..self.body.len(), link.clone()));
            if matches!(link, Target::Web(_)) { ACCENT } else { FG }
        } else if self.quote {
            SOFT
        } else {
            FG
        };
        self.runs.push(TextRun {
            len: s.len(),
            font: face,
            color: rgb(color).into(),
            background_color: code.then(|| rgb(HOVER).into()),
            underline: None,
            strikethrough: (fmt.strike > 0).then(StrikethroughStyle::default),
        })
    }
    fn depth(&self) -> usize {
        self.level.saturating_sub(1)
    }
    /// The links within the bytes `range`, counted from its start.
    fn links_in(&self, range: Range<usize>, place: &Place) -> Vec<(Range<usize>, select::Link)> {
        let inside = self.links.iter().filter(|(l, _)| l.start < range.end && range.start < l.end);
        inside
            .filter_map(|(l, target)| {
                let part = l.start.max(range.start) - range.start..l.end.min(range.end) - range.start;
                let link: select::Link = match target.clone() {
                    Target::Web(href) => Rc::new(move |_, cx| cx.open_url(&href)),
                    Target::File(to, _) => place.file(&to)?,
                };
                Some((part, link))
            })
            .collect()
    }
    /// Names of files that lead somewhere look like links.
    fn show_files(&mut self, place: &Place) {
        for (range, target) in &self.links {
            let mut start = 0;
            for run in &mut self.runs {
                if range.contains(&start) && matches!(target, Target::File(to, _) if place.file(to).is_some()) {
                    run.color = rgb(ACCENT).into();
                }
                start += run.len;
            }
        }
    }
    /// The element that paints this paragraph's runs: the custom wrapper for
    /// inline code in a compact panel, the styled text otherwise.
    fn content(self, place: Place, compact: bool) -> AnyElement {
        if compact && !self.inline_code.is_empty() {
            return inline::InlineParagraph { text: self, place }.into_any_element();
        }
        let links = self.links_in(0..self.body.len(), &place);
        div().child(Words::new(&place, 0, self.body).runs(self.runs).links(links)).into_any_element()
    }
    fn view(self, place: Place, compact: bool, form: fn(Self) -> Form) -> Div {
        let d = div()
            .text_size(px(if compact { 14. } else { 15. }))
            .line_height(px(if compact { 21.7 } else { 24. }))
            .min_w_0()
            .ml(px(18. * self.depth() as f32))
            .when(self.quote, |d| d.pl(px(12.)).border_l_2().border_color(rgb(HOVER)));
        let (marker, marker_run, mut body) = self.split_marker();
        body.show_files(&place);
        place.holds(|| (body.body.clone().into(), form(body.clone())));
        match marker {
            // The marker leaves the wrapped body and is painted beside it: the
            // continuation rows of a wrapped item then hang under the text of
            // its first line instead of returning to the edge.
            Some(marker) => d.child(
                row()
                    .items_start()
                    .child(StyledText::new(SharedString::from(marker)).with_runs(vec![marker_run]))
                    .child(div().min_w_0().flex_1().child(body.content(place, compact))),
            ),
            None => d.child(body.content(place, compact)),
        }
    }
    /// The first run of a list item, painted beside the body instead of in it,
    /// and this paragraph without it. Everything counted in the body or its runs
    /// moves with the shortened body.
    fn split_marker(mut self) -> (Option<String>, TextRun, Paragraph) {
        let Some(marker) = self.indent.clone() else { return (None, TextRun::default(), self) };
        if !self.body.starts_with(&marker) || self.runs.first().is_some_and(|run| run.len != marker.len()) {
            return (None, TextRun::default(), self);
        }
        let marker_run = self.runs.remove(0);
        self.body.drain(..marker.len());
        let links = self.links.iter_mut().map(|(range, _)| range);
        links.chain(self.written.iter_mut().map(|(range, _)| range)).for_each(|range| {
            range.start -= marker.len();
            range.end -= marker.len();
        });
        self.inline_code.iter_mut().for_each(|index| *index -= 1);
        (Some(marker), marker_run, self)
    }
}
#[derive(Clone)]
enum Block {
    Text(Paragraph),
    Code(Rc<CodeBlock>),
    Rule,
    Row(Vec<Paragraph>, bool),
}
/// A code block, with what its text means worked out once.
struct CodeBlock {
    lang: String,
    raw: String,
    config: Option<Suggestion>,
    /// Its colours and lines, once it is drawn.
    drawn: RefCell<Option<code::Code>>,
    diff: OnceCell<code::Diff>,
}
impl CodeBlock {
    fn new(lang: String, raw: String, config: Option<Suggestion>) -> Self {
        Self { lang, raw, config, drawn: Default::default(), diff: OnceCell::new() }
    }
    fn drawn(&self) -> RefMut<'_, code::Code> {
        RefMut::map(self.drawn.borrow_mut(), |code| code.get_or_insert_with(|| code::Code::new(&self.lang, &self.raw)))
    }
    /// Goes on from what an earlier part of the same block has read.
    fn follow(&self, earlier: &Self) {
        if self.lang == earlier.lang
            && let Some(mut code) = earlier.drawn.take()
            // a block that names no language may have become clear
            && (!self.lang.is_empty() || code.known())
        {
            code.grow(&self.raw);
            self.drawn.replace(Some(code));
        }
    }
}

pub(super) fn hash(value: impl Hash) -> u64 {
    let mut state = DefaultHasher::new();
    value.hash(&mut state);
    state.finish()
}

impl Paragraph {
    fn hash(&self, state: &mut DefaultHasher) {
        (&self.body, &self.inline_code, self.level, self.quote).hash(state);
        for run in &self.runs {
            (run.len, run.font.weight == FontWeight::SEMIBOLD, run.font.style == FontStyle::Italic).hash(state);
        }
    }
}
impl Block {
    /// Names what the block's height depends on besides the width.
    fn key(&self) -> u64 {
        let mut state = DefaultHasher::new();
        std::mem::discriminant(self).hash(&mut state);
        match self {
            Self::Text(p) => p.hash(&mut state),
            Self::Code(code) => (&code.raw, &code.lang).hash(&mut state),
            Self::Rule => {}
            Self::Row(cells, header) => {
                header.hash(&mut state);
                cells.iter().for_each(|p| p.hash(&mut state));
            }
        }
        state.finish()
    }
}
fn flush(out: &mut Vec<Block>, line: &mut Paragraph) {
    if !line.body.is_empty() {
        line.link_names();
        out.push(Block::Text(std::mem::take(line)))
    }
}
fn blocks(source: &str) -> Vec<Block> {
    let mut out = Vec::new();
    parse_into(source, &mut out);
    out
}

// A blank line inside an unfinished list or code fence is still part of that
// block. Use the parser's top-level boundaries instead of matching delimiters.
fn parse_into(source: &str, out: &mut Vec<Block>) -> (usize, usize) {
    tally("markdown parses", 1);
    let mut settled = (0, out.len());
    let mut depth = 0usize;
    let mut fmt = Format::default();
    let mut line = Paragraph::default();
    let mut code: Option<(String, String)> = None;
    let mut cells = Vec::new();
    let mut picture = 0;
    let opt = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    for (event, range) in Parser::new_ext(source, opt).into_offset_iter() {
        match &event {
            Event::Start(_) => depth += 1,
            Event::End(_) => depth -= 1,
            _ => {}
        }
        let boundary = depth == 0 && matches!(event, Event::End(_) | Event::Rule);
        match event {
            Event::Start(tag) => match tag {
                Tag::Heading { level, .. } => {
                    fmt.bold += 1;
                    line.heading = level as usize
                }
                Tag::Strong => fmt.bold += 1,
                Tag::Emphasis => fmt.italic += 1,
                Tag::Strikethrough => fmt.strike += 1,
                Tag::BlockQuote(_) => {
                    flush(out, &mut line);
                    fmt.quote += 1
                }
                Tag::Link { dest_url, .. } => {
                    let lower = dest_url.to_ascii_lowercase();
                    if fmt.image == 0 && (lower.starts_with("http://") || lower.starts_with("https://")) {
                        fmt.link = Some(Target::Web(dest_url.to_string()))
                    } else if fmt.image == 0 {
                        fmt.link = file(&dest_url).map(|to| Target::File(to, Some(dest_url.to_string())))
                    }
                }
                Tag::Image { .. } => {
                    fmt.image += 1;
                    picture = line.body.len()
                }
                Tag::CodeBlock(kind) => {
                    flush(out, &mut line);
                    let lang = match kind {
                        CodeBlockKind::Fenced(info) => info.split_whitespace().next().unwrap_or_default().to_string(),
                        _ => String::new(),
                    };
                    code = Some((lang, String::new()));
                }
                Tag::List(start) => {
                    flush(out, &mut line);
                    fmt.lists.push(start)
                }
                Tag::Item => {
                    let marker = match fmt.lists.last_mut() {
                        Some(Some(n)) => {
                            let s = format!("{n}.  ");
                            *n = n.saturating_add(1);
                            s
                        }
                        _ => "•  ".into(),
                    };
                    line.indent = Some(marker.clone());
                    line.add(&marker, &fmt, false)
                }
                Tag::TableHead => fmt.bold += 1,
                _ => {}
            },
            Event::End(tag) => match tag {
                TagEnd::Heading(_) => {
                    fmt.bold -= 1;
                    flush(out, &mut line)
                }
                TagEnd::Strong => fmt.bold -= 1,
                TagEnd::Emphasis => fmt.italic -= 1,
                TagEnd::Strikethrough => fmt.strike -= 1,
                TagEnd::BlockQuote(_) => {
                    flush(out, &mut line);
                    fmt.quote -= 1
                }
                TagEnd::List(_) => {
                    fmt.lists.pop();
                }
                TagEnd::Link => fmt.link = None,
                TagEnd::Image => {
                    fmt.image -= 1;
                    line.written.retain(|(part, _)| part.end <= picture);
                    line.written(picture, &source[range.clone()])
                }
                TagEnd::Paragraph | TagEnd::Item | TagEnd::HtmlBlock => flush(out, &mut line),
                TagEnd::TableCell => {
                    line.link_names();
                    cells.push(std::mem::take(&mut line))
                }
                TagEnd::TableHead | TagEnd::TableRow => {
                    let header = tag == TagEnd::TableHead;
                    if header {
                        fmt.bold -= 1;
                        cells.iter_mut().for_each(|p: &mut Paragraph| p.head = true)
                    }
                    out.push(Block::Row(std::mem::take(&mut cells), header));
                }
                TagEnd::CodeBlock => {
                    if let Some((lang, mut raw)) = code.take() {
                        if raw.ends_with('\n') {
                            raw.pop();
                        }
                        let config = suggestion(&raw);
                        out.push(Block::Code(Rc::new(CodeBlock::new(lang, raw, config))));
                    }
                }
                _ => {}
            },
            Event::Text(s) => {
                if let Some((_, raw)) = &mut code {
                    raw.push_str(&s)
                } else {
                    let (at, before) = (line.body.len(), &source[..range.start]);
                    line.add(&s, &fmt, false);
                    // the backslash of an escape is in no event
                    let slashes = before.len() - before.trim_end_matches('\\').len();
                    let escaped = slashes % 2 == 1 && s.starts_with(|c: char| c.is_ascii_punctuation());
                    line.written(at, &source[range.start - usize::from(escaped)..range.end])
                }
            }
            Event::Html(s) | Event::InlineHtml(s) => line.add(&s, &fmt, false),
            Event::Code(s) => {
                line.inline_code.push(line.runs.len());
                line.add(&s, &fmt, true);
            }
            Event::SoftBreak => line.add("\n", &fmt, false),
            Event::HardBreak => {
                let at = line.body.len();
                line.add("\n", &fmt, false);
                line.written(at, &source[range.clone()])
            }
            Event::Rule => {
                flush(out, &mut line);
                out.push(Block::Rule)
            }
            Event::TaskListMarker(done) => line.add(if done { "[x] " } else { "[ ] " }, &fmt, true),
            _ => {}
        }
        if boundary {
            let tail = &source[range.end..];
            let rest = if source[..range.end].ends_with('\n') {
                tail
            } else {
                let Some((end, rest)) = tail.split_once('\n') else { continue };
                if !end.trim().is_empty() {
                    continue;
                }
                rest
            };
            if let Some((blank, after)) = rest.split_once('\n')
                && blank.trim().is_empty()
            {
                settled = (source.len() - after.len(), out.len());
            }
        }
    }
    flush(out, &mut line);
    settled
}

#[derive(Default)]
pub(super) struct Parsed {
    source: String,
    content: Vec<Block>,
    keys: Vec<u64>,
    heights: rows::Heights,
    /// The heights inside the blocks that are long enough to be drawn in pieces, by block.
    inside: HashMap<usize, rows::Heights>,
    settled: (usize, usize),
    live: bool,
}

impl Parsed {
    fn update(&mut self, source: &str, live: bool) {
        if self.live == live && self.source == source {
            return;
        }
        // A complete parse at the end resolves references defined later in the
        // document. A replacement patch must never keep stale blocks.
        let (start, count) = if live && self.live && source.starts_with(&self.source) { self.settled } else { (0, 0) };
        let earlier = self.content.split_off(count);
        let (bytes, blocks) = parse_into(&source[start..], &mut self.content);
        for blocks in self.content[count..].iter().zip(&earlier) {
            if let (Block::Code(now), Block::Code(earlier)) = blocks {
                now.follow(earlier);
            }
        }
        self.settled = (start + bytes, blocks);
        self.keys.truncate(count);
        self.keys.extend(self.content[count..].iter().map(Block::key));
        self.live = live;
        self.source.clear();
        self.source.push_str(source);
    }
    fn block(&mut self, i: usize, id: String, place: Place, look: Look, cx: &Cx) -> Div {
        block(self.content[i].clone(), i, id, place, look, self.inside.entry(i).or_default(), cx)
    }
}
impl Desktop {
    /// The answer in turn `turn`. Its text is parsed when it changes, and only the blocks on screen are laid out.
    pub(super) fn reply_body(&self, salty: bool, turn: usize, place: Place, source: &str, width: f32, cx: &Cx) -> Div {
        let pane = usize::from(salty);
        let c = self.s.conv(salty);
        let live = c.streaming && turn + 1 == c.turns.len();
        let mut replies = self.streams[pane].replies.borrow_mut();
        let parsed = replies.entry(turn).or_default();
        parsed.update(source, live);
        let look = Look::of(&parsed.content, salty, width);
        let id = format!("reply-{}-{turn}", self.s.conv(salty).id);
        if place.copying() {
            let count = parsed.content.len();
            return div().children((0..count).map(|i| parsed.block(i, format!("{id}-{i}"), place.at(i), look, cx)));
        }
        let keys = parsed.keys.iter().map(|key| hash((key, look.mixed)));
        let build = cx.processor(move |ui: &mut Desktop, i: usize, _, cx| {
            let mut replies = ui.streams[pane].replies.borrow_mut();
            match replies.get_mut(&turn).filter(|p| i < p.content.len()) {
                Some(parsed) => parsed.block(i, format!("{id}-{i}"), place.at(i), look, cx).into_any_element(),
                None => Empty.into_any_element(),
            }
        });
        col().w_full().min_w_0().child(rows::measured(&parsed.heights, width, keys, build).gap(look.gap()))
    }
}
/// The code card whose Copy was just clicked, and the timer that puts its label back.
#[derive(Default)]
pub(super) struct CodeCopied {
    pub(super) id: Option<String>,
    _timer: Option<Task<()>>,
}
impl Global for CodeCopied {}

/// A code block card: the code, then a bar with its label, Copy and, for a config suggestion, the button that opens it
/// in the config editor. Salty's suggest_config calls draw the same card for the block they would write, labelled
/// with that block.
pub(super) fn code_card(
    id: String,
    place: Place,
    lang: String,
    raw: String,
    config: Option<Suggestion>,
    cx: &Cx,
) -> Div {
    card(id, place, Rc::new(CodeBlock::new(lang, raw, config)), None, cx)
}
fn card(id: String, place: Place, code: Rc<CodeBlock>, inside: Option<(&rows::Heights, f32)>, cx: &Cx) -> Div {
    const INSET: f32 = 14.;
    let body = if matches!(code.lang.as_str(), "diff" | "patch") {
        // it says itself what it holds, which is the lines it shows
        code.diff.get_or_init(|| code::Diff::new(&code.raw, "")).block(Some(&place))
    } else {
        place.holds(|| (code.raw.clone().into(), Form::Code(code.lang.clone())));
        let ground = div()
            .px(px(INSET))
            .py(px(10.))
            .text_size(px(13.))
            .text_color(rgb(0xd7d9dc))
            .font_family("Geist Mono")
            .line_height(px(20.8));
        let fill = |lines: &code::Code| match inside {
            Some((heights, width)) => ground.child(lines.rows(Some(&place), heights, width - 2. * INSET)),
            None => ground.child(lines.whole(Some(&place))),
        };
        // a long chat is measured whole when it opens: its code is read when it is shown
        if rows::measuring() { fill(&code::Code::with(None, &code.raw)) } else { fill(&code.drawn()) }
    };
    let title = code.config.as_ref().map(|config| match config {
        Suggestion::Config(_) => t("Use in the editor"),
        Suggestion::Entry(_) | Suggestion::Edit(_) => t("Save to config"),
    });
    let copied = cx.try_global::<CodeCopied>().is_some_and(|c| c.id.as_deref() == Some(id.as_str()));
    let key = id.clone();
    let source = code.clone();
    let copy = compact_button(if copied { t("Copied") } else { t("Copy") }, false)
        .id(SharedString::from(format!("{id}-copy")))
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(cx.listener(move |_, _, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(source.raw.clone()));
            // the button says Copied for a moment, like Copy image; a later copy of any card takes over
            let delay = cx.background_executor().timer(std::time::Duration::from_millis(1500));
            let mine = key.clone();
            let timer = cx.spawn(async move |this, cx| {
                delay.await;
                let _ = this.update(cx, |_, cx| {
                    if cx.global::<CodeCopied>().id.as_deref() == Some(mine.as_str()) {
                        cx.global_mut::<CodeCopied>().id = None;
                    }
                    cx.notify();
                });
            });
            cx.set_global(CodeCopied { id: Some(key.clone()), _timer: Some(timer) });
            cx.notify();
        }));
    let bar = row()
        .gap(px(8.))
        .px(px(10.))
        .py(px(8.))
        .bg(rgb(0x1c1d20))
        .when(code.config.is_some(), |d| d.measure("config-actions", cx))
        .child(label(code.lang.clone(), 12.5, 0x84878e).font_family("Geist Mono").min_w_0().flex_1().truncate())
        .child(div().flex_none().child(copy).when(code.config.is_some(), |d| d.measure("config-copy", cx)))
        .when_some(title, |d, title| {
            d.child(action(
                cx,
                SharedString::from(format!("{id}-review")),
                compact_button(title, true).measure("config-review", cx),
                move |s| {
                    if let Some(cfg) = &code.config {
                        s.review(cfg)
                    }
                },
            ))
        });
    col().flex_none().overflow_hidden().rounded(px(8.)).bg(rgb(CARD)).child(body).child(bar)
}
/// How the blocks of one text are drawn: a panel's smaller type, the gap that text with inline code needs, the width.
#[derive(Clone, Copy)]
struct Look {
    compact: bool,
    mixed: bool,
    width: Option<f32>,
}
impl Look {
    fn of(content: &[Block], compact: bool, width: impl Into<Option<f32>>) -> Self {
        let mixed = compact && content.iter().any(|b| matches!(b, Block::Text(p) if !p.inline_code.is_empty()));
        Self { compact, mixed, width: width.into() }
    }
    fn gap(self) -> f32 {
        if self.mixed { 12. } else { 8. }
    }
}
pub(super) fn message(source: &str, turn: &str, place: Place, compact: bool, cx: &Cx) -> Div {
    let content = blocks(source);
    let look = Look::of(&content, compact, None);
    col().w_full().min_w_0().gap(px(look.gap())).children(
        content
            .into_iter()
            .enumerate()
            .map(|(i, b)| block(b, i, format!("{turn}-{i}"), place.at(i), look, &Default::default(), cx)),
    )
}
fn block(content: Block, i: usize, id: String, place: Place, look: Look, inside: &rows::Heights, cx: &Cx) -> Div {
    tally("blocks", 1);
    let compact = look.compact;
    match content {
        Block::Text(p) => p.view(place, compact, Form::Prose),
        Block::Code(code) => card(id, place, code, look.width.map(|width| (inside, width)), cx)
            .when(compact && !look.mixed, |d| d.mt(px(if i == 0 { 10. } else { 2. }))),
        Block::Rule => {
            place.holds(|| ("".into(), Form::Rule));
            div().h(px(1.)).bg(rgb(HOVER))
        }
        Block::Row(cells, header) => {
            let form: fn(Paragraph) -> Form = if header { |p| Form::Cell(p, true) } else { |p| Form::Cell(p, false) };
            row().items_start().border_b_1().border_color(rgb(HOVER)).when(header, |d| d.bg(rgb(CARD))).children(
                cells
                    .into_iter()
                    .enumerate()
                    .map(|(j, p)| div().min_w_0().flex_1().px(px(6.)).child(p.view(place.at(j), compact, form))),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Block, blocks, split};
    #[test]
    fn mixed_paragraph_ranges_keep_code_and_links_separate() {
        let data = blocks("Use `peer` and [`split`](https://example.org).");
        let Block::Text(p) = &data[0] else { panic!() };
        assert_eq!(p.body, "Use peer and split.");
        assert_eq!(p.inline_code, [1, 3]);
        assert_eq!(&p.body[p.links[0].0.clone()], "split");
    }

    #[test]
    fn only_http_links_are_active_and_html_remains_literal() {
        let data = blocks(
            "**Test** [ok](https://example.org) [no](file:///tmp/a) ![label](https://example.org/image) <b>literal</b>",
        );
        let Block::Text(p) = &data[0] else { panic!() };
        assert_eq!(p.links.len(), 1);
        assert_eq!(&p.body[p.links[0].0.clone()], "ok");
        assert_eq!(p.body, "Test ok no label <b>literal</b>");
        assert_eq!(p.runs.iter().map(|r| r.len).sum::<usize>(), p.body.len());
    }
    #[test]
    fn list_items_carry_their_marker_out_of_the_wrapped_body() {
        let data = blocks("- one\n- two with **bold**");
        let Block::Text(p) = &data[0] else { panic!() };
        assert_eq!(p.indent.as_deref(), Some("•  "));
        let (marker, _, body) = p.clone().split_marker();
        assert_eq!(marker.as_deref(), Some("•  "));
        assert_eq!(body.body, "one");
        assert_eq!(body.runs.iter().map(|r| r.len).sum::<usize>(), body.body.len());
        let Block::Text(p) = &data[1] else { panic!() };
        let (marker, _, body) = p.clone().split_marker();
        assert_eq!(marker.as_deref(), Some("•  "));
        assert_eq!(body.body, "two with bold");
        // a plain paragraph keeps its whole body for the wrapped text
        let data = blocks("Just prose.");
        let Block::Text(p) = &data[0] else { panic!() };
        assert_eq!(p.clone().split_marker().0, None);
    }
    #[test]
    fn split_marker_shifts_link_ranges_and_inline_code_marks() {
        let data = blocks("- [`x`](https://example.org) and `y`");
        let Block::Text(p) = &data[0] else { panic!() };
        assert_eq!(p.inline_code, [1, 3]);
        assert_eq!(&p.body[p.links[0].0.clone()], "x");
        let (marker, _, body) = p.clone().split_marker();
        assert_eq!(marker.as_deref(), Some("•  "));
        assert_eq!(body.body, "x and y");
        assert_eq!(body.inline_code, [0, 2]);
        assert_eq!(&body.body[body.links[0].0.clone()], "x");
        assert_eq!(body.runs.iter().map(|r| r.len).sum::<usize>(), body.body.len());
    }
    #[test]
    fn code_is_kept_verbatim_and_tables_remain_structured() {
        let data = blocks("~~~diff example\n-a\n+b\n~~~\n\n|A|B|\n|---|---|\n|1|2|");
        assert!(matches!(&data[0],Block::Code(c) if c.lang=="diff"&&c.raw=="-a\n+b"));
        assert!(matches!(&data[1],Block::Row(row,true) if row.len()==2));
        assert!(matches!(&data[2],Block::Row(row,false) if row[0].body=="1"));
    }
    #[test]
    fn leading_thoughts_never_leak_into_the_answer() {
        assert_eq!(split("", "  <think> x"), ("x", "", false));
        assert_eq!(split("", "<think> x </think>\nY"), ("x", "Y", true));
        assert_eq!(split("explicit", ""), ("explicit", "", false));
    }
    #[test]
    fn streaming_reuses_complete_blocks_but_keeps_code_and_lists_together() {
        let mut parsed = super::Parsed::default();
        let first = "**Ready** to go.\n\n";
        parsed.update(&format!("{first}~~~rust\nlet x = 1;\n\n"), true);
        assert_eq!(parsed.settled, (first.len(), 1));
        let Block::Text(p) = &parsed.content[0] else { panic!() };
        let storage = p.body.as_ptr();
        let code = format!("{first}~~~rust\nlet x = 1;\n\nlet y = 2;\n~~~\n\n");
        parsed.update(&format!("{code}1. one\n\n2. two"), true);
        assert_eq!(parsed.settled, (code.len(), 2));
        let Block::Text(p) = &parsed.content[0] else { panic!() };
        assert_eq!(p.body.as_ptr(), storage);
        assert!(matches!(&parsed.content[1],Block::Code(c) if c.raw=="let x = 1;\n\nlet y = 2;"));
        assert!(matches!(&parsed.content[3],Block::Text(p) if p.body.starts_with("2.")));
        parsed.update("A new **answer**", true);
        assert_eq!(parsed.content.len(), 1);
        assert!(matches!(&parsed.content[0],Block::Text(p) if p.body=="A new answer"));
    }

    #[test]
    fn finishing_markdown_resolves_references_in_earlier_paragraphs() {
        let mut parsed = super::Parsed::default();
        let first = "A [link][ref] and a 🚲.\n\n";
        parsed.update(first, true);
        assert_eq!(parsed.settled, (first.len(), 1));
        let source = format!("{first}[ref]: https://example.org\n");
        parsed.update(&source, true);
        parsed.update(&source, false);
        assert!(matches!(&parsed.content[0], Block::Text(p) if p.links.len()==1 && p.body=="A link and a 🚲."));
    }
}
