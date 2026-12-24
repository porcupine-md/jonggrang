//! Markdown preview: pulldown-cmark events rendered to ratatui lines for a
//! given width (headings, emphasis, lists, task lists, quotes, highlighted
//! code blocks, tables, links as text + url, rules).
use crate::highlight::{highlight_block, syntax_for_token};
use crate::text::{plain, str_width, truncate, width, wrap_words, Spans};
use pulldown_cmark::{Alignment, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

const CODE_BG: Color = Color::Rgb(36, 40, 48);

fn dim() -> Style {
    Style::new().fg(Color::DarkGray)
}

struct Prefix {
    first: Spans,
    rest: Spans,
    pending: bool,
}

struct Table {
    aligns: Vec<Alignment>,
    rows: Vec<Vec<Spans>>,
    row: Vec<Spans>,
    head_rows: usize,
}

struct R {
    width: usize,
    out: Vec<Line<'static>>,
    prefixes: Vec<Prefix>,
    inline: Spans,
    styles: Vec<Style>,
    lists: Vec<Option<u64>>,
    code: Option<(String, String)>,
    table: Option<Table>,
    links: Vec<(String, usize)>,
    need_blank: bool,
    done_task: bool,
}

impl R {
    fn style(&self) -> Style {
        self.styles.iter().fold(Style::new(), |a, s| a.patch(*s))
    }

    fn push_text(&mut self, t: &str) {
        let st = self.style();
        self.inline.push(Span::styled(t.to_string(), st));
    }

    fn prefix_width(&self) -> usize {
        self.prefixes.iter().map(|p| width(&p.rest)).sum()
    }

    fn content_width(&self) -> usize {
        self.width.saturating_sub(self.prefix_width()).max(4)
    }

    fn emit(&mut self, content: Spans) {
        let mut spans: Spans = Vec::new();
        for p in &mut self.prefixes {
            if p.pending {
                spans.extend(p.first.iter().cloned());
                p.pending = false;
            } else {
                spans.extend(p.rest.iter().cloned());
            }
        }
        spans.extend(content);
        self.out.push(Line::from(spans));
    }

    fn blank_line(&mut self) {
        let spans: Spans = self
            .prefixes
            .iter()
            .flat_map(|p| p.rest.iter().cloned())
            .collect();
        let trimmed = plain(&spans).trim_end().is_empty();
        self.out.push(if trimmed {
            Line::default()
        } else {
            Line::from(spans)
        });
    }

    fn flush_inline(&mut self) {
        if self.inline.is_empty() {
            return;
        }
        let spans = std::mem::take(&mut self.inline);
        let w = self.content_width();
        // Hard breaks split the run into separately wrapped segments.
        let mut seg: Spans = Vec::new();
        let mut segs: Vec<Spans> = Vec::new();
        for s in spans {
            let mut parts = s.content.split('\n').peekable();
            while let Some(p) = parts.next() {
                if !p.is_empty() {
                    seg.push(Span::styled(p.to_string(), s.style));
                }
                if parts.peek().is_some() {
                    segs.push(std::mem::take(&mut seg));
                }
            }
        }
        segs.push(seg);
        for seg in segs {
            let rows = wrap_words(&seg, w);
            for r in rows {
                self.emit(r);
            }
        }
    }

    fn start_block(&mut self) {
        self.flush_inline();
        let after_marker = self.prefixes.last().is_some_and(|p| p.pending);
        if self.need_blank && !after_marker && !self.out.is_empty() {
            self.blank_line();
        }
        self.need_blank = false;
    }

    fn end_block(&mut self) {
        self.flush_inline();
        self.need_blank = true;
    }

    fn code_block(&mut self, lang: &str, src: &str) {
        let lines: Vec<String> = src.lines().map(crate::text::sanitize).collect();
        let colored = match syntax_for_token(lang) {
            Some(s) => highlight_block(s, &lines),
            None => lines
                .iter()
                .map(|l| vec![Span::styled(l.clone(), Style::new().fg(Color::Gray))])
                .collect(),
        };
        let w = self.content_width();
        let bg = Style::new().bg(CODE_BG);
        let label = lang
            .split([',', ' ', '{'])
            .next()
            .unwrap_or("")
            .trim()
            .to_string();
        if !label.is_empty() {
            let pad = w.saturating_sub(str_width(&label) + 1);
            self.emit(vec![
                Span::styled(" ".repeat(pad), bg),
                Span::styled(format!("{label} "), bg.fg(Color::DarkGray)),
            ]);
        }
        for row in colored {
            let mut spans: Spans = vec![Span::styled(" ", bg)];
            spans.extend(
                row.into_iter()
                    .map(|s| Span::styled(s.content, s.style.bg(CODE_BG))),
            );
            let mut spans = truncate(spans, w);
            let used = width(&spans);
            if used < w {
                spans.push(Span::styled(" ".repeat(w - used), bg));
            }
            self.emit(spans);
        }
    }

    fn table(&mut self, t: Table) {
        let ncols = t.rows.iter().map(Vec::len).max().unwrap_or(0);
        if ncols == 0 {
            return;
        }
        let mut widths = vec![1usize; ncols];
        for r in &t.rows {
            for (i, c) in r.iter().enumerate() {
                widths[i] = widths[i].max(width(c));
            }
        }
        let avail = self.content_width().saturating_sub(3 * (ncols - 1));
        while widths.iter().sum::<usize>() > avail {
            let (i, &m) = widths
                .iter()
                .enumerate()
                .max_by_key(|(_, w)| **w)
                .unwrap_or((0, &0));
            if m <= 3 {
                break;
            }
            widths[i] -= 1;
        }
        let sep = Span::styled(" │ ", dim());
        for (ri, r) in t.rows.iter().enumerate() {
            let mut spans: Spans = Vec::new();
            for (ci, w) in widths.iter().enumerate() {
                if ci > 0 {
                    spans.push(sep.clone());
                }
                let cell = truncate(r.get(ci).cloned().unwrap_or_default(), *w);
                let pad = w.saturating_sub(width(&cell));
                let (l, rr) = match t.aligns.get(ci) {
                    Some(Alignment::Right) => (pad, 0),
                    Some(Alignment::Center) => (pad / 2, pad - pad / 2),
                    _ => (0, pad),
                };
                if l > 0 {
                    spans.push(Span::raw(" ".repeat(l)));
                }
                spans.extend(cell);
                if rr > 0 && ci + 1 < ncols {
                    spans.push(Span::raw(" ".repeat(rr)));
                }
            }
            self.emit(spans);
            if ri + 1 == t.head_rows {
                let rule: Vec<String> = widths.iter().map(|w| "─".repeat(*w)).collect();
                self.emit(vec![Span::styled(rule.join("─┼─"), dim())]);
            }
        }
    }

    fn event(&mut self, ev: Event) {
        match ev {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(t) => match &mut self.code {
                Some((_, buf)) => buf.push_str(&t),
                None => self.push_text(&t),
            },
            Event::Code(t) => {
                let st = self.style().fg(Color::Rgb(230, 190, 120)).bg(CODE_BG);
                self.inline.push(Span::styled(t.to_string(), st));
            }
            Event::SoftBreak => self.push_text(" "),
            Event::HardBreak => self.push_text("\n"),
            Event::Rule => {
                self.start_block();
                let w = self.content_width();
                self.emit(vec![Span::styled("─".repeat(w), dim())]);
                self.need_blank = true;
            }
            Event::Html(t) | Event::InlineHtml(t) => {
                let s = t.trim_end_matches('\n');
                self.inline.push(Span::styled(s.to_string(), dim()));
                if t.ends_with('\n') {
                    self.inline.push(Span::raw("\n"));
                }
            }
            Event::FootnoteReference(l) => {
                self.inline.push(Span::styled(format!("[^{l}]"), dim()));
            }
            Event::TaskListMarker(done) => {
                let (g, st) = if done {
                    ("☑ ", Style::new().fg(Color::Green))
                } else {
                    ("☐ ", Style::new().fg(Color::Yellow))
                };
                match self.prefixes.last_mut() {
                    Some(p) if p.pending && width(&p.first) == 2 => {
                        p.first = vec![Span::styled(g, st)];
                    }
                    _ => self.inline.push(Span::styled(g, st)),
                }
                if done {
                    self.styles.push(dim());
                    self.done_task = true;
                }
            }
            Event::InlineMath(t) | Event::DisplayMath(t) => self.push_text(&t),
        }
    }

    fn start(&mut self, tag: Tag) {
        match tag {
            Tag::Paragraph => self.start_block(),
            Tag::Heading { level, .. } => {
                self.start_block();
                let st = match level {
                    HeadingLevel::H1 | HeadingLevel::H2 | HeadingLevel::H3 => {
                        Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD)
                    }
                    _ => Style::new().add_modifier(Modifier::BOLD),
                };
                self.styles.push(st);
            }
            Tag::BlockQuote(_) => {
                self.start_block();
                let bar = vec![Span::styled("│ ", Style::new().fg(Color::Magenta))];
                self.prefixes.push(Prefix {
                    first: bar.clone(),
                    rest: bar,
                    pending: false,
                });
                self.styles
                    .push(Style::new().fg(Color::Gray).add_modifier(Modifier::ITALIC));
            }
            Tag::CodeBlock(kind) => {
                self.start_block();
                let lang = match kind {
                    CodeBlockKind::Fenced(l) => l.to_string(),
                    CodeBlockKind::Indented => String::new(),
                };
                self.code = Some((lang, String::new()));
            }
            Tag::HtmlBlock => self.start_block(),
            Tag::List(start) => {
                let nested = !self.lists.is_empty();
                if nested {
                    self.flush_inline();
                } else {
                    self.start_block();
                }
                self.lists.push(start);
            }
            Tag::Item => {
                self.flush_inline();
                let depth = self.lists.len().saturating_sub(1);
                let marker = match self.lists.last_mut() {
                    Some(Some(n)) => {
                        let m = format!("{n}. ");
                        *n += 1;
                        m
                    }
                    _ => ["• ", "◦ ", "▪ "][depth % 3].to_string(),
                };
                let w = str_width(&marker);
                self.prefixes.push(Prefix {
                    first: vec![Span::styled(marker, Style::new().fg(Color::Cyan))],
                    rest: vec![Span::raw(" ".repeat(w))],
                    pending: true,
                });
            }
            Tag::FootnoteDefinition(l) => {
                self.start_block();
                self.inline.push(Span::styled(format!("[^{l}]: "), dim()));
            }
            Tag::Table(aligns) => {
                self.start_block();
                self.table = Some(Table {
                    aligns,
                    rows: Vec::new(),
                    row: Vec::new(),
                    head_rows: 0,
                });
            }
            Tag::TableHead => self.styles.push(Style::new().add_modifier(Modifier::BOLD)),
            Tag::TableRow | Tag::TableCell => self.inline.clear(),
            Tag::Emphasis => self
                .styles
                .push(Style::new().add_modifier(Modifier::ITALIC)),
            Tag::Strong => self.styles.push(Style::new().add_modifier(Modifier::BOLD)),
            Tag::Strikethrough => self
                .styles
                .push(Style::new().add_modifier(Modifier::CROSSED_OUT)),
            Tag::Link { dest_url, .. } => {
                self.links.push((dest_url.to_string(), self.inline.len()));
                self.styles.push(
                    Style::new()
                        .fg(Color::Blue)
                        .add_modifier(Modifier::UNDERLINED),
                );
            }
            Tag::Image { dest_url, .. } => {
                self.links.push((dest_url.to_string(), self.inline.len()));
                self.inline.push(Span::styled("[image: ", dim()));
                self.styles.push(dim());
            }
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph => self.end_block(),
            TagEnd::Heading(level) => {
                self.styles.pop();
                let text_w = width(&self.inline);
                self.flush_inline();
                let w = text_w.min(self.content_width());
                match level {
                    HeadingLevel::H1 => self.emit(vec![Span::styled(
                        "━".repeat(w),
                        Style::new().fg(Color::Cyan),
                    )]),
                    HeadingLevel::H2 => self.emit(vec![Span::styled("─".repeat(w), dim())]),
                    _ => {}
                }
                self.need_blank = true;
            }
            TagEnd::BlockQuote(_) => {
                self.end_block();
                self.prefixes.pop();
                self.styles.pop();
            }
            TagEnd::CodeBlock => {
                if let Some((lang, buf)) = self.code.take() {
                    self.code_block(&lang, &buf);
                }
                self.need_blank = true;
            }
            TagEnd::HtmlBlock => self.end_block(),
            TagEnd::List(_) => {
                self.flush_inline();
                self.lists.pop();
                self.need_blank = true;
            }
            TagEnd::Item => {
                self.flush_inline();
                if self.done_task {
                    self.styles.pop();
                    self.done_task = false;
                }
                self.prefixes.pop();
                self.need_blank = false;
            }
            TagEnd::FootnoteDefinition => self.end_block(),
            TagEnd::Table => {
                if let Some(t) = self.table.take() {
                    self.table(t);
                }
                self.need_blank = true;
            }
            TagEnd::TableHead => {
                self.styles.pop();
                if let Some(t) = &mut self.table {
                    let row = std::mem::take(&mut t.row);
                    t.rows.push(row);
                    t.head_rows = t.rows.len();
                }
            }
            TagEnd::TableRow => {
                if let Some(t) = &mut self.table {
                    let row = std::mem::take(&mut t.row);
                    t.rows.push(row);
                }
            }
            TagEnd::TableCell => {
                let cell = std::mem::take(&mut self.inline);
                if let Some(t) = &mut self.table {
                    t.row.push(cell);
                }
            }
            TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough => {
                self.styles.pop();
            }
            TagEnd::Link => {
                self.styles.pop();
                if let Some((url, at)) = self.links.pop() {
                    let text = plain(&self.inline[at.min(self.inline.len())..]);
                    let bare = url.trim_start_matches("mailto:");
                    if !url.is_empty() && !url.starts_with('#') && text.trim() != bare {
                        self.inline.push(Span::styled(format!(" ({url})"), dim()));
                    }
                }
            }
            TagEnd::Image => {
                self.styles.pop();
                if let Some((url, _)) = self.links.pop() {
                    self.inline.push(Span::styled(format!("] ({url})"), dim()));
                }
            }
            _ => {}
        }
    }
}

/// Render `src` for a pane `width` columns wide.
pub fn render(src: &str, width: usize) -> Vec<Line<'static>> {
    let opts = Options::ENABLE_TABLES
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_FOOTNOTES;
    let mut r = R {
        width: width.max(8),
        out: Vec::new(),
        prefixes: vec![Prefix {
            first: vec![Span::raw(" ")],
            rest: vec![Span::raw(" ")],
            pending: false,
        }],
        inline: Vec::new(),
        styles: Vec::new(),
        lists: Vec::new(),
        code: None,
        table: None,
        links: Vec::new(),
        need_blank: false,
        done_task: false,
    };
    for ev in Parser::new_ext(src, opts) {
        r.event(ev);
    }
    r.flush_inline();
    // Trailing spaces only cost width in snapshots; keep styled padding.
    r.out
}
