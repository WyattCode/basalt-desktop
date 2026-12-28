//! A drawing is an untrusted document: a model writes it, or it comes with a project. `sketch` makes one that is still
//! being written drawable, `read` and `affordable` refuse one that would take too much time or memory to draw.
//! Nothing here runs a script, opens a file or asks the network, and neither does the renderer.
use crate::i18n::t;
use anyhow::{Result, ensure};
use resvg::usvg::{self, roxmltree};
use std::collections::HashMap;

/// How much one drawing may be.
pub struct Limits {
    /// Of the source.
    pub bytes: usize,
    /// Elements, after every `use`, marker, mask and pattern has put its copies in place.
    pub nodes: f64,
    /// Elements inside elements, references followed. Reading and drawing go as deep: see `on_own_stack`.
    pub depth: usize,
    /// Pixels painted, layers and effects included.
    pub pixels: f64,
    /// What the layers open at one time hold.
    pub memory: f64,
}
/// A drawing that is still being written: it is drawn many times.
pub const SKETCH: Limits = Limits { bytes: 256 << 10, nodes: 5e3, depth: 48, pixels: 1.5e9, memory: 256e6 };
/// A file the panel opens: drawn once, and large maps and charts have to open.
pub const FILE: Limits = Limits { bytes: 32 << 20, nodes: 4e5, depth: 128, pixels: 4e10, memory: 1.5e9 };

/// Run the reading and drawing of one drawing on a thread of its own. The deepest one allowed needs more stack than the
/// 512 KB a worker thread of macOS has, and one that the renderer panics on ends the thread and not the app.
pub fn on_own_stack<T: Send>(draw: impl FnOnce() -> Result<T> + Send) -> Result<T> {
    std::thread::scope(|scope| {
        let thread = std::thread::Builder::new().name("drawing".into()).stack_size(8 << 20);
        thread.spawn_scoped(scope, draw)?.join().unwrap_or_else(|_| anyhow::bail!(t("It could not be drawn.")))
    })
}

const TOO_MUCH: &str = "This drawing is too complex to show.";

pub fn is_svg(path: &str) -> bool {
    path.rsplit_once('.').is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("svg"))
}

/// What a sketch keeps. The rest goes with everything in it: scripts, foreign content, pictures, animations.
const KEPT: &str = " svg g a defs symbol use switch style path rect circle ellipse line polyline polygon text tspan \
    textPath marker linearGradient radialGradient stop pattern clipPath mask filter feBlend feColorMatrix \
    feComponentTransfer feComposite feDropShadow feFlood feFuncA feFuncB feFuncG feFuncR feGaussianBlur feMerge \
    feMergeNode feMorphology feOffset feTurbulence feDisplacementMap ";
/// Elements that put something on the page: before the first of them there is nothing to draw.
const SHAPES: &str = " path rect circle ellipse line polyline polygon text use ";
/// Elements that only hold what others refer to.
const STORES: &str = " defs symbol clipPath mask pattern marker ";
fn among(list: &str, name: &str) -> bool {
    !name.contains(' ') && list.contains(&format!(" {name} "))
}

/// The start of a drawing as a whole document: cut after the last tag that is complete, with everything still open
/// closed. None while there is nothing to draw, or when it is over the limits.
pub fn sketch(source: &str) -> Option<String> {
    if source.len() > SKETCH.bytes {
        return None;
    }
    let mut out = String::with_capacity(source.len() + 256);
    let mut open: Vec<&str> = vec![];
    // where the style element being read began: half a style sheet is left out
    let mut style = 0;
    let mut drawable = false;
    let mut rest = source;
    while let Some(at) = rest.find('<') {
        let words = open.last().is_some_and(|n| matches!(*n, "text" | "tspan" | "textPath" | "style"));
        if words {
            characters(&rest[..at], &mut out);
        }
        rest = &rest[at..];
        if rest[1..].starts_with(|c: char| !c.is_ascii_alphabetic() && !matches!(c, '/' | '!' | '?')) {
            // it begins no tag
            if words {
                out.push_str("&lt;");
            }
            rest = &rest[1..];
            continue;
        }
        // the next piece of markup, or the cut: everything from a piece that is not complete is left out
        let Some(end) = markup_end(rest) else { break };
        let piece = &rest[..end];
        rest = &rest[end..];
        if let Some(text) = piece.strip_prefix("<![CDATA[") {
            if !open.is_empty() {
                escaped(&text[..text.len() - 3], &mut out);
            }
        } else if let Some(name) = piece.strip_prefix("</") {
            let name = name[..name.len() - 1].trim();
            // a closing tag without its element is a slip of the model; one that closes several closes them all
            if let Some(i) = open.iter().rposition(|n| *n == name) {
                open.drain(i..).rev().for_each(|n| close(n, &mut out));
            }
            if open.is_empty() && !out.is_empty() {
                break;
            }
        } else if !piece.starts_with("<!") && !piece.starts_with("<?") {
            let inner = piece[1..piece.len() - 1].trim_end();
            let whole = inner.ends_with('/');
            let inner = inner.trim_end_matches('/');
            let name = &inner[..inner.find(char::is_whitespace).unwrap_or(inner.len())];
            let kept = if open.is_empty() { name == "svg" } else { among(KEPT, name) && open.len() < SKETCH.depth };
            if !kept {
                if !whole && !open.is_empty() {
                    let Some(end) = rest.find(&format!("</{name}")) else { break };
                    rest = &rest[end..];
                }
                continue;
            }
            if name == "style" {
                style = out.len();
            }
            out.push('<');
            out.push_str(name);
            if open.is_empty() {
                out.push_str(r#" xmlns="http://www.w3.org/2000/svg""#);
            }
            attributes(name, &inner[name.len()..], &mut out);
            drawable |= among(SHAPES, name) && !open.iter().any(|n| among(STORES, n));
            if whole {
                out.push_str("/>");
                if open.is_empty() {
                    break;
                }
            } else {
                out.push('>');
                open.push(name);
            }
        }
    }
    if open.last() == Some(&"style") {
        out.truncate(style);
        open.pop();
    }
    while let Some(name) = open.pop() {
        close(name, &mut out);
    }
    drawable.then_some(out)
}

/// More than any element of a drawing has.
const ATTRIBUTES: usize = 64;

fn close(name: &str, out: &mut String) {
    out.push_str("</");
    out.push_str(name);
    out.push('>');
}

/// Where the piece of markup `s` starts with ends. None when its end is not there yet.
fn markup_end(s: &str) -> Option<usize> {
    let after = |start: &str, end: &str| Some(start.len() + s[start.len()..].find(end)? + end.len());
    if s.starts_with("<!--") {
        return after("<!--", "-->");
    }
    if s.starts_with("<![CDATA[") {
        return after("<![CDATA[", "]]>");
    }
    if s.starts_with("<?") {
        return after("<?", "?>");
    }
    // a `>` inside a quoted value or in the brackets of a doctype ends nothing
    let (mut quote, mut brackets) = (None, 0);
    for (i, c) in s.char_indices() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '[') => brackets += 1,
            (None, ']') => brackets -= 1,
            (None, '>') if brackets <= 0 => return Some(i + 1),
            _ => {}
        }
    }
    None
}

/// The attributes in `s` that belong to a drawing, each once and well formed.
fn attributes(element: &str, mut s: &str, out: &mut String) {
    let mut seen: Vec<&str> = vec![];
    while let Some(eq) = s.find('=') {
        let name = s[..eq].split_whitespace().next_back().unwrap_or_default();
        let value = s[eq + 1..].trim_start();
        let Some(quote) = value.chars().next().filter(|c| matches!(c, '"' | '\'')) else {
            s = &s[eq + 1..];
            continue;
        };
        let Some(end) = value[1..].find(quote) else { return };
        let (value, after) = (&value[1..=end], &value[end + 2..]);
        s = after;
        let name = if name == "xlink:href" { "href" } else { name };
        let plain = name.starts_with(|c: char| c.is_ascii_alphabetic())
            && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
        let link = name == "href" && !(value.starts_with('#') && !matches!(element, "a" | "image"));
        if seen.len() == ATTRIBUTES {
            return;
        }
        if !plain || link || name.starts_with("on") || name == "xmlns" || seen.contains(&name) {
            continue;
        }
        seen.push(name);
        out.push(' ');
        out.push_str(name);
        out.push_str("=\"");
        characters(value, out);
        out.push('"');
    }
}

/// Text as a document may hold it: references that mean a character stay, a bare `&` becomes one.
fn characters(mut s: &str, out: &mut String) {
    while let Some(at) = s.find('&') {
        escaped(&s[..at], out);
        s = &s[at..];
        let end = s.bytes().take(12).position(|b| b == b';');
        let known = end.map(|e| &s[1..e]).filter(|name| {
            let digits = name.strip_prefix('#').filter(|n| n.chars().all(|c| c.is_ascii_alphanumeric()));
            let code = digits.and_then(|n| match n.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok(),
                None => n.parse().ok(),
            });
            matches!(*name, "amp" | "lt" | "gt" | "quot" | "apos") || code.and_then(char::from_u32).is_some_and(allowed)
        });
        if let Some(name) = known {
            out.push_str(&s[..name.len() + 2]);
            s = &s[name.len() + 2..];
        } else {
            out.push_str("&amp;");
            s = &s[1..];
        }
    }
    escaped(s, out);
}
fn allowed(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r') || c >= ' ' && !matches!(c, '\u{fffe}' | '\u{ffff}')
}
fn escaped(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '"' => out.push_str("&quot;"),
            '>' => out.push_str("&gt;"),
            c if allowed(c) => out.push(c),
            _ => {}
        }
    }
}

type Node<'a> = roxmltree::Node<'a, 'a>;

/// How large an element is with everything in it and everything it refers to.
#[derive(Clone, Copy)]
struct Extent {
    nodes: f64,
    /// Of lines and paths: a marker is copied to each.
    points: f64,
    height: usize,
}
struct Weights<'a> {
    ids: HashMap<&'a str, Node<'a>>,
    /// None while the element is being measured: meeting it again is a loop.
    done: HashMap<roxmltree::NodeId, Option<Extent>>,
    depth: usize,
}

/// The ids a value refers to as `url(#id)`.
fn urls(value: &str) -> impl Iterator<Item = &str> {
    value.split("url(").skip(1).filter_map(|v| {
        let v = v.split(')').next()?.trim().trim_matches(['"', '\'']);
        v.strip_prefix('#')
    })
}
fn points(value: &str) -> f64 {
    let (mut commands, mut numbers, mut inside) = (0, 0, false);
    for b in value.bytes() {
        let digit = b.is_ascii_digit() || b == b'.';
        numbers += usize::from(digit && !inside || b == b'.');
        commands += usize::from(b.is_ascii_alphabetic());
        inside = digit;
    }
    (commands + numbers / 2) as f64
}

impl<'a> Weights<'a> {
    fn of(&mut self, n: Node<'a>, at: usize) -> Result<Extent> {
        ensure!(at <= self.depth, t("This drawing is nested too deeply to show."));
        if let Some(known) = self.done.get(&n.id()) {
            return known.ok_or_else(|| anyhow::anyhow!(t("This drawing refers to itself.")));
        }
        self.done.insert(n.id(), None);
        let mut sum = Extent { nodes: 1., points: 0., height: 0 };
        for a in n.attributes() {
            if matches!(a.name(), "d" | "points") {
                sum.points += points(a.value());
                continue;
            }
            // a matrix is applied whole to every pixel
            ensure!(a.name() != "kernelMatrix" || a.value().len() < 1024, t(TOO_MUCH));
            let link = a.name() == "href" && n.tag_name().name() != "a";
            let href = a.value().trim().strip_prefix('#').filter(|_| link);
            for id in href.into_iter().chain(urls(a.value()).filter(|_| !a.name().starts_with("marker"))) {
                self.add(&mut sum, id, at)?;
            }
        }
        for child in n.children() {
            if child.is_text() {
                sum.nodes += child.text().map_or(0, str::len) as f64 / 16.;
            } else if child.is_element() {
                let e = self.of(child, at + 1)?;
                sum.nodes += e.nodes;
                sum.points += e.points;
                sum.height = sum.height.max(e.height);
            }
        }
        sum.height += 1;
        self.done.insert(n.id(), Some(sum));
        Ok(sum)
    }
    /// What the element `id` adds where it is referred to.
    fn add(&mut self, sum: &mut Extent, id: &str, at: usize) -> Result<()> {
        let Some(n) = self.ids.get(id).copied() else { return Ok(()) };
        let e = self.of(n, at + 1)?;
        let flat = n.tag_name().name().ends_with("Gradient");
        sum.nodes += if flat { e.nodes / 8. } else { e.nodes };
        sum.points += e.points;
        sum.height = sum.height.max(e.height);
        Ok(())
    }
}

/// Read a drawing, unless it is over the limits: a few hundred bytes can stand for millions of elements.
pub fn read(text: &str, limits: &Limits, resolvers: &usvg::Resolvers) -> Result<usvg::Tree> {
    ensure!(text.len() <= limits.bytes, t(TOO_MUCH));
    let options =
        roxmltree::ParsingOptions { allow_dtd: true, nodes_limit: 4 * limits.nodes as u32, ..Default::default() };
    let doc = roxmltree::Document::parse_with_options(text, options)?;
    let mut ids = HashMap::new();
    let (mut sheets, mut markers, mut middle) = (String::new(), vec![], false);
    for n in doc.descendants().filter(Node::is_element) {
        if let Some(id) = n.attribute("id") {
            ids.entry(id).or_insert(n);
        }
        match n.tag_name().name() {
            "marker" => markers.push(n),
            "style" => n.children().filter_map(|c| c.text()).for_each(|t| sheets.push_str(t)),
            _ => {}
        }
        middle |=
            n.attributes().any(|a| a.name() == "marker-mid" || a.name() == "style" && a.value().contains("marker"));
    }
    let mut weights = Weights { ids, done: HashMap::new(), depth: limits.depth };
    let whole = weights.of(doc.root_element(), 1)?;
    // a rule can apply to every element, and so does what it refers to
    let mut each = Extent { nodes: 1. + sheets.matches('{').count() as f64 / 16., points: 0., height: 0 };
    let refers: Vec<_> = urls(&sheets).collect();
    ensure!(refers.len() <= 256, t(TOO_MUCH));
    for id in refers {
        weights.add(&mut each, id, 1)?;
    }
    let mut nodes = whole.nodes;
    middle |= sheets.contains("marker");
    let copies = if middle { whole.points } else { 2. * whole.nodes };
    let mut height = 0;
    for n in markers {
        let e = weights.of(n, 1)?;
        nodes += copies * e.nodes;
        height = height.max(e.height);
    }
    ensure!(nodes * each.nodes <= limits.nodes, t(TOO_MUCH));
    ensure!(whole.height + each.height + height <= limits.depth, t("This drawing is nested too deeply to show."));
    let options = usvg::Options { max_depth: 2 * limits.depth as u32, ..Default::default() };
    Ok(usvg::Tree::from_xmltree(&doc, &options, resolvers)?)
}

/// What drawing takes: pixels painted, and bytes held at the most.
#[derive(Clone, Copy, Default, Debug)]
struct Work {
    pixels: f64,
    memory: f64,
}
impl Work {
    fn then(&mut self, other: Work) {
        self.pixels += other.pixels;
        self.memory = self.memory.max(other.memory);
    }
}

/// Whether a drawing can be painted at `scale` within the limits.
pub fn affordable(tree: &usvg::Tree, scale: f32, limits: &Limits) -> Result<()> {
    let room = f64::from(tree.size().width() * scale) * f64::from(tree.size().height() * scale);
    let work = group(tree.root(), room, f64::from(scale));
    ensure!(work.pixels <= limits.pixels && work.memory <= limits.memory, t(TOO_MUCH));
    Ok(())
}

fn area(width: f32, height: f32, scale: f64) -> f64 {
    f64::from(width) * scale * f64::from(height) * scale
}

/// The work of a group's children on a canvas of `room` pixels.
fn group(g: &usvg::Group, room: f64, scale: f64) -> Work {
    let mut sum = Work::default();
    for child in g.children() {
        match child {
            usvg::Node::Group(g) => sum.then(layer(g, room, scale)),
            usvg::Node::Text(t) => sum.then(layer(t.flattened(), room, scale)),
            usvg::Node::Image(image) => {
                sum.pixels += room;
                if let usvg::ImageKind::SVG(tree) = image.kind() {
                    let mut inner = group(tree.root(), room, scale);
                    inner.memory += 4. * room;
                    sum.then(inner);
                }
            }
            usvg::Node::Path(p) => {
                let size = p.abs_stroke_bounding_box().map_or(0., |b| area(b.width(), b.height(), scale)).min(room);
                let count = p.data().len() as f64;
                sum.pixels += 2. * size + 32. * count;
                if let Some(dash) = p.stroke().and_then(|s| s.dasharray()) {
                    let b = p.data().bounds();
                    let length = count * f64::from(b.width() + b.height());
                    sum.pixels += 64. * (length / f64::from(dash.iter().sum::<f32>())).min(1e6);
                }
                let paints = [p.fill().map(|f| f.paint()), p.stroke().map(|s| s.paint())];
                for paint in paints.into_iter().flatten() {
                    let usvg::Paint::Pattern(pattern) = paint else { continue };
                    let (sx, sy) = p.abs_transform().pre_concat(pattern.transform()).get_scale();
                    let tile = area(pattern.rect().width() * sx, pattern.rect().height() * sy, scale);
                    let mut inner = group(pattern.root(), tile, scale * f64::from(sx.max(sy)));
                    inner.pixels += tile;
                    inner.memory += 4. * tile;
                    sum.then(inner);
                }
            }
        }
    }
    sum
}

fn layer(g: &usvg::Group, room: f64, scale: f64) -> Work {
    let mut work = group(g, room, scale);
    if !g.should_isolate() {
        return work;
    }
    // an effect reaches beyond the canvas, up to five times its width and height
    let reach = if g.filters().is_empty() { room } else { 25. * room };
    let size = g.abs_layer_bounding_box().map_or(0., |b| area(b.width(), b.height(), scale)).min(reach);
    let steps: usize = g.filters().iter().map(|f| f.nodes().len()).sum();
    let mut held = 4. * size;
    work.pixels += size * (1. + 8. * steps as f64);
    if steps > 0 {
        held += 16. * size;
    }
    let mut inner = Work::default();
    let mut mask = g.mask();
    while let Some(m) = mask {
        held += 5. * size;
        inner.then(group(m.root(), size, scale));
        inner.pixels += 2. * size;
        mask = m.mask();
    }
    let mut clip = g.clip_path();
    while let Some(c) = clip {
        held += 5. * size;
        inner.then(group(c.root(), size, scale));
        inner.pixels += 2. * size;
        clip = c.clip_path();
    }
    work.then(inner);
    work.memory += held;
    work
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(text: &str, limits: &Limits) -> Result<usvg::Tree> {
        read(text, limits, &usvg::Resolvers::default())
    }
    fn whole(body: &str) -> String {
        format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">{body}</svg>"#)
    }

    const PELICAN: &str = r##"<?xml version="1.0"?>
<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd">
<!-- a > b <svg> -->
<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="400" height="300" viewBox='0 0 400 300'>
  <defs>
    <linearGradient id="sky" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#8cf"/><stop offset="1" stop-color="#fff"/></linearGradient>
    <style><![CDATA[ .wheel > circle { fill: none; stroke: #222; stroke-width: 4 } ]]></style>
    <filter id="soft"><feGaussianBlur stdDeviation="3"/></filter>
    <g id="spoke"><line x1="0" y1="-30" x2="0" y2="30" stroke="#555"/></g>
  </defs>
  <rect width="400" height="300" fill="url(#sky)"/>
  <g class="wheel" transform="translate(120 220)"><circle r="40"/><use xlink:href="#spoke"/><use href="#spoke" transform="rotate(60)"/></g>
  <ellipse cx="200" cy="140" rx="60" ry="40" fill="#fafafa" filter="url(#soft)" opacity=".9"/>
  <text x="200" y="280" text-anchor="middle">Pelican &amp; bicycle, 2 < 3 &copy;</text>
</svg>
"##;

    #[test]
    fn every_start_of_a_drawing_is_a_whole_document_and_the_end_is_all_of_it() {
        let first = PELICAN.find("<rect").unwrap();
        let first = first + PELICAN[first..].find('>').unwrap() + 1;
        for (at, _) in PELICAN.char_indices() {
            let Some(text) = sketch(&PELICAN[..at]) else {
                assert!(at < first, "nothing at {at}");
                continue;
            };
            assert!(at >= first, "drawn before the first shape is there");
            let tree = plain(&text, &SKETCH).unwrap_or_else(|e| panic!("cut at {at}: {e}\n{text}"));
            assert_eq!((tree.size().width(), tree.size().height()), (400., 300.));
            affordable(&tree, 2., &SKETCH).unwrap();
        }
        let text = sketch(PELICAN).unwrap();
        for kept in [
            "url(#sky)",
            ".wheel &gt; circle",
            r##"<use href="#spoke"/>"##,
            "Pelican &amp; bicycle, 2 &lt; 3 ",
            "&amp;copy;",
        ] {
            assert!(text.contains(kept), "{kept} is missing in {text}");
        }
        assert_eq!(text.matches("<g").count(), text.matches("</g>").count());
        // a tag shows once it is complete
        let circle = PELICAN.find("<circle").unwrap();
        let end = circle + PELICAN[circle..].find('>').unwrap();
        assert!(!sketch(&PELICAN[..end]).unwrap().contains("<circle"));
        assert!(sketch(&PELICAN[..=end]).unwrap().contains("<circle"));
    }

    #[test]
    fn nothing_that_runs_or_loads_is_kept() {
        let text = sketch(
            r##"<svg viewBox="0 0 9 9" onload="x()" width=5 id="a" id="b"><script>if (a < b) { x("</g>") }</script>
            <foreignObject><p>hi<br></p></foreignObject><image href="http://127.0.0.1/a.png"/><feImage href="file:///etc/passwd"/>
            <a href="http://e/"><rect width="1" height="1" onclick='x()' fill="red"/></a><use href="http://e/x.svg#y"/>
            <animate attributeName="x"/><rect style="fill:&#1;&bad;blue" x="&#x41;"/><iframe src="http://e"></iframe></svg>
            <svg><circle r="1"/></svg>"##,
        )
        .unwrap();
        for gone in [
            "onload", "onclick", "script", "foreign", "image", "Image", "http://1", "http://e", "animate", "iframe",
            "&#1;", "circle",
        ] {
            assert!(!text.contains(gone), "{gone} is still in {text}");
        }
        assert!(text.contains(r#"fill="red""#) && text.contains("&#x41;") && !text.contains(r#"id="b""#));
        plain(&text, &SKETCH).unwrap();
    }

    #[test]
    fn slips_of_the_model_do_not_end_the_picture() {
        let text =
            sketch(r#"<svg viewBox="0 0 9 9"><g><g><rect width="1" height="1"/></g></i></g></g><circle r="1"/>"#)
                .unwrap();
        assert!(text.ends_with(r#"<circle r="1"/></svg>"#), "{text}");
        plain(&text, &SKETCH).unwrap();
        for nothing in ["", "<", "<sv", "<svg", "<svg>", "an svg: <b>", "<svg><g></g></svg>", "<html><rect/></html>"] {
            assert!(sketch(nothing).is_none(), "{nothing}");
        }
        assert!(sketch(&format!("<svg><rect/>{}", " ".repeat(SKETCH.bytes))).is_none());
    }

    /// Each of these is small, and would take minutes or gigabytes to draw.
    #[test]
    fn drawings_that_stand_for_far_more_than_they_say_are_refused() {
        let mut bomb = String::from(r#"<defs><g id="l0"><rect width="1" height="1"/></g>"#);
        for i in 1..12 {
            bomb += &format!(r#"<g id="l{i}">{}</g>"#, format!(r##"<use href="#l{}"/>"##, i - 1).repeat(10));
        }
        let vertices = "M0 0".to_owned() + &"h1v1".repeat(4000);
        let marked = |attr: &str| {
            let shapes = "<rect width='1' height='1'/>".repeat(100);
            format!(r##"<marker id="m">{shapes}</marker><path {attr} d="{vertices}"/>"##)
        };
        let tall = |n: usize| "<g opacity='.9'>".repeat(n) + "<rect width='99' height='99'/>" + &"</g>".repeat(n);
        let masks = "<rect width='1' height='1' class='m'/>".repeat(1500);
        let covers = "<rect width='1' height='1'/>".repeat(1000);
        for (name, body) in [
            ("uses", bomb + "</defs><use href='#l11'/>"),
            ("markers", marked("marker-mid='url(#m)'")),
            ("markers in a style", marked("style='marker:url(#m)'")),
            ("masks by a rule", format!("<mask id='k'>{covers}</mask><style>.m{{mask:url(#k)}}</style>{masks}")),
            ("a loop", "<g id='a'><use href='#b'/></g><g id='b'><use href='#a'/></g>".into()),
            ("nesting", tall(5000)),
            (
                "a matrix",
                format!(
                    "<filter id='f'><feConvolveMatrix order='100' kernelMatrix='{}'/></filter><rect filter='url(#f)' width='9' height='9'/>",
                    "1 ".repeat(10_000)
                ),
            ),
        ] {
            assert!(plain(&whole(&body), &SKETCH).is_err(), "{name}");
            assert!(plain(&whole(&body), &FILE).is_err() || name == "masks by a rule", "{name} as a file");
        }
        let layers = |body: String| affordable(&plain(&whole(&body), &SKETCH).unwrap(), 20., &SKETCH);
        assert!(layers(tall(5)).is_ok());
        for (name, body) in [
            ("layers", tall(40)),
            ("a tile", "<pattern id='p' width='1e5' height='1e5' patternUnits='userSpaceOnUse'><rect width='9' height='9'/></pattern><rect width='9' height='9' fill='url(#p)'/>".into()),
            ("effects", format!("<filter id='f' x='-9' y='-9' width='19' height='19'>{}</filter><rect width='99' height='99' filter='url(#f)'/>", "<feGaussianBlur stdDeviation='9'/>".repeat(40))),
        ] {
            assert!(layers(body).is_err(), "{name}");
        }
    }

    #[test]
    fn large_files_that_people_have_still_open() {
        let place = |i: usize| format!("<path d='M{} {}l1 2 1-1z' fill='#{:03x}'/>", i % 97, i / 700, i % 4096);
        let map = (0..60_000).map(place).collect::<String>();
        let tree = plain(&whole(&map), &FILE).unwrap();
        affordable(&tree, 8., &FILE).unwrap();
        assert!(plain(&whole(&map), &SKETCH).is_err());
        let icons = format!(
            "<defs><symbol id='s' viewBox='0 0 9 9'>{}</symbol></defs>{}",
            "<path d='M0 0h9v9z'/>".repeat(20),
            "<use href='#s' width='9' height='9'/>".repeat(500)
        );
        affordable(&plain(&whole(&icons), &FILE).unwrap(), 8., &FILE).unwrap();
        let arrow = "<marker id='m'><path d='M0 0L9 5L0 9z'/></marker>".to_owned()
            + &"<line x2='9' y2='9' marker-end='url(#m)'/>".repeat(200);
        plain(&whole(&arrow), &SKETCH).unwrap();
    }

    #[test]
    fn the_deepest_drawing_fits_its_stack_and_a_panic_is_an_error() {
        let nested = |open: &str, close: &str, n: usize| {
            whole(&format!(
                "<mask id='m'><rect width='9' height='9' fill='#fff'/></mask>{}<rect width='9' height='9'/>{}",
                open.repeat(n),
                close.repeat(n)
            ))
        };
        for (open, close) in [
            ("<g>", "</g>"),
            ("<g opacity='.999' mask='url(#m)' transform='rotate(.1)'>", "</g>"),
            ("<svg>", "</svg>"),
            ("<switch>", "</switch>"),
        ] {
            let text = nested(open, close, FILE.depth - 6);
            let drawn = on_own_stack(|| {
                let tree = plain(&text, &FILE)?;
                affordable(&tree, 1., &FILE)?;
                let mut page = resvg::tiny_skia::Pixmap::new(100, 100).unwrap();
                resvg::render(&tree, Default::default(), &mut page.as_mut());
                Ok(page.pixels().iter().filter(|p| p.alpha() > 0).count())
            });
            assert!(drawn.unwrap() > 0, "{open}");
        }
        assert!(on_own_stack::<()>(|| panic!("a fault of the renderer")).is_err());
    }
}
