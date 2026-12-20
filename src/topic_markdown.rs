use crate::inline::{Inline, Span};
use pulldown_cmark::{Alignment, CodeBlockKind, Event, Options, Tag, TagEnd};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Marker {
    Bullet,
    Quote,
    Number(u64),
    Task { checked: bool, byte: usize },
}

#[derive(Default)]
pub struct Line<'a> {
    pub spans: Vec<Span<'a>>,
    pub heading: u8,
    pub indent: usize,
    pub marker: Option<Marker>,
}
impl Line<'_> {
    pub fn scale(&self) -> f32 {
        match self.heading {
            1 => 1.55,
            2 => 1.36,
            3 => 1.20,
            4.. => 1.12,
            _ => 1.,
        }
    }
    pub fn inset(&self, font: f32) -> f32 {
        (self.indent.min(5) as f32 * 0.9
            + match self.marker {
                Some(Marker::Number(n)) => 1.2 + n.checked_ilog10().unwrap_or(0) as f32 * 0.58,
                Some(_) => 1.4,
                None => 0.,
            })
            * font
    }
}

#[derive(Default)]
pub struct Table<'a> {
    pub align: Vec<Alignment>,
    pub rows: Vec<Vec<Vec<Span<'a>>>>,
}

pub enum Block<'a> {
    Line(Line<'a>),
    Table(Table<'a>),
    Drawing(crate::drawing::Kind, String),
}

#[derive(Default)]
pub struct Rich<'a>(pub Vec<Block<'a>>);
impl<'a> Rich<'a> {
    fn line(&mut self, line: &mut Line<'a>) {
        if !line.spans.is_empty() || line.marker.is_some() {
            self.0.push(Block::Line(std::mem::take(line)));
        }
    }
}

pub fn parse(source: &str) -> Option<Rich<'_>> {
    let candidate = source.lines().any(|s| {
        let s = s.trim_start();
        s.starts_with(['#', '-', '*', '+', '=', '>'])
            || s.contains('|')
            || s.starts_with(|c: char| c.is_ascii_digit())
    });
    let markup = crate::markup::has(source);
    if !candidate && !markup && !source.contains("```") && !source.contains("~~~") {
        return None;
    }
    parse_blocks(source, markup)
}

// Table cells use the same block painter even for a single unstyled line.
pub(crate) fn cell(source: &str) -> Rich<'_> {
    parse_blocks(source, true).unwrap_or_default()
}
fn parse_blocks(source: &str, markup: bool) -> Option<Rich<'_>> {
    let mut blocks = Rich::default();
    let mut line = Line::default();
    let mut list = Vec::<Option<u64>>::new();
    let mut table = None::<Table<'_>>;
    let mut inline = Inline::default();
    let mut rich = markup;
    let mut quotes = 0usize;
    let mut drawing: Option<(crate::drawing::Kind, String)> = None;
    for (ev, range) in crate::markup::events(
        source,
        Options::ENABLE_TABLES
            | Options::ENABLE_TASKLISTS
            | Options::ENABLE_STRIKETHROUGH
            | Options::ENABLE_MATH,
    ) {
        if blocks.0.len() >= 256 {
            break;
        }
        if let Some((_, body)) = &mut drawing {
            match ev {
                Event::Text(text) => body.push_str(&text),
                Event::End(TagEnd::CodeBlock) => {
                    let (kind, source) = drawing.take().unwrap();
                    blocks.0.push(Block::Drawing(kind, source));
                }
                _ => (),
            }
            continue;
        }
        match ev {
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info)))
                if crate::drawing::Kind::from_info(&info).is_some() =>
            {
                blocks.line(&mut line);
                drawing = Some((
                    crate::drawing::Kind::from_info(&info).unwrap(),
                    String::new(),
                ));
                rich = true;
            }
            Event::Start(Tag::BlockQuote(_)) => {
                blocks.line(&mut line);
                quotes += 1;
                rich = true;
            }
            Event::End(TagEnd::BlockQuote(_)) => {
                blocks.line(&mut line);
                quotes = quotes.saturating_sub(1);
            }
            Event::Start(Tag::Heading { level, .. }) => {
                rich = true;
                if !line.spans.is_empty() {
                    blocks.line(&mut line);
                }
                line.heading = level as u8;
            }
            Event::Start(Tag::List(start)) => {
                rich = true;
                blocks.line(&mut line);
                list.push(start);
            }
            Event::End(TagEnd::List(_)) => {
                blocks.line(&mut line);
                list.pop();
            }
            Event::Start(Tag::Item) => {
                blocks.line(&mut line);
                line.indent = list.len().saturating_sub(1);
                line.marker = Some(match list.last_mut() {
                    Some(Some(n)) => {
                        let marker = Marker::Number(*n);
                        *n = n.saturating_add(1);
                        marker
                    }
                    _ => Marker::Bullet,
                });
            }
            Event::TaskListMarker(checked) => {
                if let Some(start) = source[range.clone()].find('[') {
                    line.marker = Some(Marker::Task {
                        checked,
                        byte: range.start + start + 1,
                    });
                }
            }
            Event::End(TagEnd::Heading(_) | TagEnd::Paragraph | TagEnd::Item) => {
                blocks.line(&mut line)
            }
            Event::Start(Tag::Table(align)) => {
                rich = true;
                blocks.line(&mut line);
                table = Some(Table {
                    align,
                    rows: vec![],
                });
            }
            Event::Start(Tag::TableHead | Tag::TableRow) => {
                if let Some(t) = table.as_mut() {
                    t.rows.push(vec![]);
                }
            }
            Event::Start(Tag::TableCell) => {
                if let Some(row) = table.as_mut().and_then(|t| t.rows.last_mut()) {
                    row.push(vec![]);
                }
            }
            Event::End(TagEnd::Table) => {
                if let Some(t) = table.take()
                    && !t.rows.is_empty()
                {
                    blocks.0.push(Block::Table(t));
                }
            }
            event => {
                let tag = matches!(&event, Event::InlineHtml(_) | Event::Html(_))
                    .then(|| crate::markup::tag(&source[range]))
                    .flatten();
                if let Some(span) = inline.span(event, tag) {
                    if let Some(cell) = table.as_mut().and_then(|t| t.rows.last_mut()?.last_mut()) {
                        cell.push(span);
                    } else {
                        if quotes > 0 && line.marker.is_none() {
                            line.marker = Some(Marker::Quote);
                            line.indent = quotes - 1;
                        }
                        line.spans.push(span);
                    }
                }
            }
        }
    }
    blocks.line(&mut line);
    rich.then_some(blocks)
}

pub fn toggle_task(source: &mut String, byte: usize) -> bool {
    let mark = match source.as_bytes().get(byte) {
        Some(b' ') => "x",
        Some(b'x' | b'X') => " ",
        _ => return false,
    };
    if byte == 0
        || source.as_bytes()[byte - 1] != b'['
        || source.as_bytes().get(byte + 1) != Some(&b']')
    {
        return false;
    }
    source.replace_range(byte..byte + 1, mark);
    true
}

pub(crate) type DrawingMeasure<'a> =
    dyn Fn(crate::drawing::Kind, &str) -> Option<eframe::egui::Vec2> + 'a;

impl Rich<'_> {
    pub fn has_math(&self) -> bool {
        self.0.iter().any(|block| match block {
            Block::Line(line) => line.spans.iter().any(|s| s.math.is_some()),
            Block::Table(table) => table
                .rows
                .iter()
                .flatten()
                .flatten()
                .any(|s| s.math.is_some()),
            Block::Drawing(..) => false,
        })
    }
    pub fn has_table(&self) -> bool {
        self.0.iter().any(|b| matches!(b, Block::Table(_)))
    }
    pub fn has_drawing(&self) -> bool {
        self.0.iter().any(|b| matches!(b, Block::Drawing(..)))
    }
    pub fn drawing_size(
        width: f32,
        font: f32,
        zoom: f32,
        natural: Option<eframe::egui::Vec2>,
    ) -> eframe::egui::Vec2 {
        use eframe::egui::vec2;
        natural.map_or_else(
            || vec2(width.min(140. * zoom), font * 1.25),
            |size| crate::drawing::fit(size * zoom, vec2(width, 380. * zoom)),
        )
    }
    pub fn drawing_width(
        &self,
        regular_width: f32,
        font: f32,
        measure: Option<&DrawingMeasure<'_>>,
    ) -> f32 {
        self.0
            .iter()
            .map(|block| match block {
                Block::Drawing(kind, source) => measure
                    .and_then(|f| f(*kind, source))
                    .map_or(regular_width, |size| {
                        Self::drawing_size(360., font, 1., Some(size)).x
                    }),
                Block::Table(_) => 360.,
                Block::Line(line) => {
                    let size = line.scale() * font;
                    let advance = line
                        .spans
                        .iter()
                        .map(|span| {
                            span.text
                                .chars()
                                .map(crate::map_font::approx_advance)
                                .sum::<f32>()
                                * span.style.size.map(f32::from).unwrap_or(size)
                        })
                        .sum::<f32>();
                    (advance + line.inset(font)).min(regular_width)
                }
            })
            .fold(56., f32::max)
    }
    pub fn height(
        &self,
        width: f32,
        font: f32,
        metrics: Option<&crate::map_font::Metrics<'_>>,
        drawing: Option<&DrawingMeasure<'_>>,
    ) -> f32 {
        self.height_measured(width, font, metrics, drawing, None)
    }
    pub fn height_measured(
        &self,
        width: f32,
        font: f32,
        metrics: Option<&crate::map_font::Metrics<'_>>,
        drawing: Option<&DrawingMeasure<'_>>,
        measure: Option<&crate::formula::TextWidth<'_>>,
    ) -> f32 {
        let rows = |spans: &[Span<'_>], width: f32, font: f32| {
            if spans.iter().any(|s| s.math.is_some())
                && let Some(box_) = crate::formula::typeset_shaped(
                    spans.iter().cloned(),
                    font,
                    width,
                    metrics,
                    measure,
                    eframe::egui::Align::LEFT,
                )
            {
                return box_.size.y;
            }
            let mut x = 0.;
            let mut lines = 1.;
            let mut tallest = font;
            for span in spans {
                let font = span.style.size.map(f32::from).unwrap_or(font);
                tallest = tallest.max(font);
                let font = if span.style.script != 0 {
                    font * 0.72
                } else {
                    font
                };
                for word in span.text.split_inclusive(char::is_whitespace) {
                    if word != "\n" {
                        let word = word.trim_end_matches('\n');
                        let w: f32 = if span.style.code {
                            word.chars().count() as f32 * 0.6
                        } else {
                            metrics.map_or_else(
                                || word.chars().map(crate::map_font::approx_advance).sum(),
                                |face| face.width(word),
                            )
                        } * font
                            * if span.style.bold { 1.10 } else { 1. };
                        if x > 0. && x + w > width {
                            lines += 1.;
                            x = 0.;
                        }
                        let wraps = (w / width).ceil().max(1.) - 1.;
                        lines += wraps;
                        x += w - wraps * width;
                    }
                    if span.text.as_ref() == "\n" || word.ends_with('\n') {
                        lines += 1.;
                        x = 0.;
                    }
                }
            }
            lines * tallest * metrics.map_or(1.28, |f| f.line_height().max(1.22))
        };
        self.0
            .iter()
            .map(|b| match b {
                Block::Line(line) => {
                    rows(
                        &line.spans,
                        (width - line.inset(font)).max(20.),
                        font * line.scale(),
                    ) + 0.25 * font
                }
                Block::Drawing(kind, source) => {
                    Self::drawing_size(width, font, 1., drawing.and_then(|f| f(*kind, source))).y
                        + 0.25 * font
                }
                Block::Table(table) => {
                    let column = width / table.align.len().max(1) as f32;
                    let pad = (font * 0.35).min(column * 0.12);
                    let cell_width = (column - 2. * pad).max(1.);
                    table
                        .rows
                        .iter()
                        .map(|r| {
                            r.iter()
                                .map(|cell| rows(cell, cell_width, font))
                                .fold(font * 1.15, f32::max)
                                + 2. * pad
                        })
                        .sum::<f32>()
                        + 0.25 * font
                }
            })
            .sum::<f32>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mixed_markdown_equations() {
        let src = r"# **\(x_1\)** and %sqrt(2)%

| $|x|$ | %|y|% |
|:---|---:|
| \[z\] | %%alpha%% |

- [ ] 50\% [ %x% ](https://example.org) `$z$`

> $x$";
        let rich = parse(src).unwrap();
        assert!(rich.has_math());
        let [
            Block::Line(title),
            Block::Table(table),
            Block::Line(task),
            Block::Line(quote),
        ] = rich.0.as_slice()
        else {
            panic!()
        };
        assert_eq!(title.heading, 1);
        assert!(title.spans[0].style.bold);
        assert_eq!(title.spans.iter().filter(|s| s.math.is_some()).count(), 2);
        let cells: Vec<_> = table
            .rows
            .iter()
            .flatten()
            .flatten()
            .map(|s| (s.text.as_ref(), s.math))
            .collect();
        assert_eq!(
            cells,
            [
                ("|x|", Some(true)),
                ("%%|y|%%", Some(true)),
                ("z", Some(false)),
                ("%%alpha%%", Some(true))
            ]
        );
        assert!(matches!(task.marker,Some(Marker::Task{byte,..}) if &src[byte..byte+1]==" "));
        assert!(
            task.spans
                .iter()
                .any(|s| s.link.is_some() && s.math.is_some())
        );
        assert!(task.spans.iter().any(|s| s.style.code && s.math.is_none()));
        assert!(
            task.spans
                .iter()
                .map(|s| s.text.as_ref())
                .collect::<String>()
                .starts_with("50%")
        );
        assert_eq!(quote.marker, Some(Marker::Quote));
    }

    #[test]
    fn parses_headings_numbered_and_nested_bullets_tables_and_tracks_tasks() {
        let mut source = "# Heading\n\n3. First\n   - Nested\n   - [ ] Check α\n\n| Name | Value |\n| :--- | ---: |\n| a | **b** |".to_owned();
        let rich = parse(&source).unwrap();
        let Block::Line(heading) = &rich.0[0] else {
            panic!()
        };
        assert_eq!(heading.heading, 1);
        let markers: Vec<_> = rich
            .0
            .iter()
            .filter_map(|b| {
                if let Block::Line(l) = b {
                    l.marker
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(markers[0], Marker::Number(3));
        assert_eq!(markers[1], Marker::Bullet);
        let Marker::Task {
            checked: false,
            byte,
        } = markers[2]
        else {
            panic!()
        };
        let Block::Table(table) = rich.0.last().unwrap() else {
            panic!()
        };
        assert_eq!(table.rows.len(), 2);
        assert!(table.rows[1][1][0].style.bold);
        assert!(toggle_task(&mut source, byte));
        assert!(source.contains("[x] Check α"));
        assert!(toggle_task(&mut source, byte));
        assert!(source.contains("[ ] Check α"));
    }
}
