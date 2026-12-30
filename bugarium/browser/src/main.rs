#![forbid(unsafe_code)]

mod landing;
mod preferences;
mod terrarium;
mod theme;
use rune::{
    App, AppSpec, Cx, El, Key, KeyEvent, Playground, ScrollSpec, Stage, Story, TextEdit, Tx, col,
    row, text, text_input,
};
use rune::{GrowthSpec, Link, LinkPaint, el, icon};
use rusqlite::Connection;
use serde::Deserialize;
use std::path::PathBuf;
use std::{cell::OnceCell, rc::Rc};
use theme::*;

#[derive(Clone, Deserialize)]
struct Evidence {
    role: String,
    url: String,
    label: String,
}

#[derive(Clone, Deserialize)]
struct Snippet {
    path: String,
    revision: String,
    code: String,
}

#[derive(Clone)]
struct Case {
    id: String,
    repo: String,
    title: String,
    description: String,
    invariant: String,
    counterfactual: String,
    quality: String,
    tags: Vec<String>,
    evidence: Vec<Evidence>,
    snippets: Vec<Snippet>,
    reproduction: String,
    related: Vec<(String, String)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Screen {
    Start,
    Results,
    Detail,
}

struct State {
    sidebar_width: f32,
    sidebar_hidden: bool,
    screen: Screen,
    cases: Vec<Case>,
    index: OnceCell<Index>,
    query: TextEdit,
    option_queries: [TextEdit; 2],
    filters: Vec<(bool, usize)>,
    picker: Option<bool>,
    selected: usize,
    load_error: Option<String>,
    hide_bugs: bool,
    landing: landing::Landing,
    flock: terrarium::Flock,
}

impl State {
    fn results(&mut self, tx: &mut Tx) {
        if self.screen == Screen::Detail {
            self.flock.reset();
        }
        self.screen = Screen::Results;
        tx.motion(rune::Spring::new(0.45, 0.));
    }

    fn choose(&mut self, index: usize, tx: &mut Tx) {
        if let Some(tag) = self.picker.take() {
            self.filters.push((tag, index));
            self.option_queries[tag as usize] = TextEdit::new("");
            self.screen = Screen::Results;
            tx.focus("search", false);
            return;
        }
        self.selected = index;
        let key = self.cases[index].id.clone();
        if self.screen != Screen::Detail {
            tx.motion(rune::Spring::new(0.4, 0.));
        }
        self.screen = Screen::Detail;
        tx.blur();
        tx.scroll_into_view(key);
    }

    fn navigate(&mut self, down: bool, tx: &mut Tx) {
        let (items, current) = if let Some(tag) = self.picker {
            (self.matching_options(tag), 0)
        } else {
            (visible(self), self.selected)
        };
        if items.is_empty() {
            return;
        }
        let pos = items
            .iter()
            .position(|&v| v == current)
            .filter(|_| self.screen == Screen::Detail);
        let next = match pos {
            Some(i) if down => (i + 1).min(items.len() - 1),
            Some(i) => i.saturating_sub(1),
            None if down => 0,
            None => items.len() - 1,
        };
        // Key repeat can otherwise stack several outgoing detail pages.
        if self.screen == Screen::Detail {
            tx.instant();
        }
        self.choose(items[next], tx);
    }
    fn load(path: &PathBuf) -> Result<Vec<Case>, String> {
        let mut flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY;
        flags.insert(rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX);
        let db = Connection::open_with_flags(path, flags).map_err(|e| e.to_string())?;
        let mut stmt = db.prepare(
            "SELECT id,repo,title,description,invariant,counterfactual,quality,tags,evidence,snippets,reproduction FROM browser_cases ORDER BY quality='verified' DESC,repo,title",
        ).map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                let tags: String = r.get(7)?;
                let evidence: String = r.get(8)?;
                let snippets: String = r.get(9)?;
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                    tags,
                    evidence,
                    snippets,
                    r.get::<_, String>(10)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        let mut cases = Vec::new();
        for row in rows {
            let (
                id,
                repo,
                title,
                description,
                invariant,
                counterfactual,
                quality,
                tags,
                evidence,
                snippets,
                reproduction,
            ) = row.map_err(|e| e.to_string())?;
            let parsed_evidence =
                serde_json::from_str(&evidence).map_err(|e| format!("{id} evidence: {e}"))?;
            let parsed_snippets =
                serde_json::from_str(&snippets).map_err(|e| format!("{id} snippets: {e}"))?;
            cases.push(Case {
                id,
                repo,
                title,
                description,
                invariant,
                counterfactual,
                quality,
                tags: tags.split_whitespace().map(str::to_owned).collect(),
                evidence: parsed_evidence,
                snippets: parsed_snippets,
                reproduction,
                related: vec![],
            });
        }
        let mut links = db
            .prepare("SELECT bug,relation,other FROM related")
            .map_err(|e| e.to_string())?;
        let pairs = links
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        for pair in pairs {
            let (a, relation, b) = pair.map_err(|e| e.to_string())?;
            for c in &mut cases {
                if c.id == a || c.id == b {
                    let label = match (relation.as_str(), c.id == a) {
                        ("fix-introduced", true) => "Regression caused by this fix",
                        ("fix-introduced", false) => "Fix that caused this regression",
                        _ => "Related case",
                    };
                    c.related
                        .push((label.into(), if c.id == a { b.clone() } else { a.clone() }));
                }
            }
        }
        Ok(cases)
    }
}

fn demo() -> Vec<Case> {
    vec![
        Case {
            id: "scroll-anchor-drift".into(), repo: "rune/runtime".into(),
            related: vec![],
            title: "Scroll anchor drifts after a row expands".into(),
            description: "Expanding a row above the viewport moves the item currently being read by several pixels.".into(),
            invariant: "A stationary visible row keeps its screen-space position during an unrelated expansion.".into(),
            counterfactual: "Compare the visible row’s position before and after a row above it expands.".into(),
            quality: "reviewed".into(), tags: vec!["dimension:scroll".into(), "severity:high".into()],
            evidence: vec![Evidence { role: "issue".into(), url: "https://github.com/anomalyco/rune/issues".into(), label: "Rune issue tracker".into() }],
            snippets: vec![Snippet { path: "runtime/scroll/anchor.rs".into(), revision: "local".into(), code: "anchor_y = measured_top - scroll_offset;\n// expected: unchanged through row reflow".into() }],
            reproduction: "Place a variable-height row above the viewport, scroll until a later row is visible, then expand the first row.".into(),
        },
        Case {
            id: "focus-return".into(), repo: "rune/a11y".into(),
            related: vec![],
            title: "Modal close loses keyboard focus".into(),
            description: "Closing the evidence dialog leaves keyboard focus on the document root.".into(),
            invariant: "Dismissal restores focus to the control that opened the dialog.".into(),
            counterfactual: "After closing the dialog, check which control has keyboard focus.".into(),
            quality: "candidate".into(), tags: vec!["dimension:focus".into(), "severity:medium".into()],
            evidence: vec![], snippets: vec![], reproduction: "Open the dialog using the keyboard and dismiss it with Escape.".into(),
        },
    ]
}

struct Index {
    repos: Vec<String>,
    tags: Vec<String>,
    search: Vec<String>,
}

impl State {
    // The catalog is immutable for the lifetime of a browser window.
    fn index(&self) -> &Index {
        self.index.get_or_init(|| Index {
            repos: repositories(&self.cases),
            tags: tags(&self.cases),
            search: self
                .cases
                .iter()
                .map(|c| {
                    format!(
                        "{} {} {} {} {} {} {}",
                        c.title,
                        c.description,
                        c.repo,
                        c.id,
                        c.invariant,
                        c.counterfactual,
                        c.tags.join(" ")
                    )
                    .to_lowercase()
                })
                .collect(),
        })
    }
    fn options(&self, by_tag: bool) -> &[String] {
        if by_tag {
            &self.index().tags
        } else {
            &self.index().repos
        }
    }
    fn matching_options(&self, tag: bool) -> Vec<usize> {
        let query = self.option_queries[tag as usize].text.to_lowercase();
        let words: Vec<_> = query.split_whitespace().collect();
        self.options(tag)
            .iter()
            .enumerate()
            .filter_map(|(i, label)| {
                if i == 0 || self.filters.contains(&(tag, i)) {
                    return None;
                }
                if words.is_empty() {
                    return Some(i);
                }
                let name = label.to_lowercase();
                (i > 0 && words.iter().all(|word| name.contains(word))).then_some(i)
            })
            .collect()
    }
}

fn visible(s: &State) -> Vec<usize> {
    if s.query.text.is_empty() && s.filters.is_empty() {
        return (0..s.cases.len()).collect();
    }
    let q = s.query.text.to_lowercase();
    let words: Vec<_> = q.split_whitespace().collect();
    let Index {
        repos,
        tags,
        search,
    } = s.index();
    let any_repo = !s.filters.iter().any(|(tag, _)| !*tag);
    s.cases
        .iter()
        .enumerate()
        .filter_map(|(i, c)| {
            let repo_ok = any_repo || s.filters.iter().any(|&(tag, i)| !tag && repos[i] == c.repo);
            let tag_ok = s
                .filters
                .iter()
                .all(|&(tag, i)| !tag || c.tags.contains(&tags[i]));
            (repo_ok && tag_ok && words.iter().all(|part| search[i].contains(part))).then_some(i)
        })
        .collect()
}

fn repositories(cases: &[Case]) -> Vec<String> {
    let mut out = vec!["All repositories".to_string()];
    out.extend(cases.iter().map(|c| c.repo.clone()));
    out[1..].sort();
    out.dedup();
    out
}

fn tags(cases: &[Case]) -> Vec<String> {
    let mut out = vec!["All tags".to_string()];
    out.extend(cases.iter().flat_map(|c| c.tags.iter().cloned()));
    out[1..].sort();
    out.dedup();
    out
}

fn evidence_meter(value: &str, t: Theme) -> El {
    let (level, label, meaning) = match value {
        "reported" => (1, "Reported", "An upstream report describes the failure."),
        "corroborated" => (2, "Corroborated", "The source code supports the report."),
        "demonstrated" => (
            3,
            "Demonstrated",
            "An upstream test or trace shows the failure.",
        ),
        "reproduced" => (4, "Reproduced", "We reproduced the failure locally."),
        "verified" => (
            5,
            "Verified",
            "We reproduced the failure and verified the fix locally.",
        ),
        _ => return text(value.to_owned()).font(t.body).color(t.muted),
    };
    let mut bars = row().gap(2.).h(16.);
    for i in 0..5 {
        let height = 5. + i as f32 * 2.75;
        bars = bars.child(
            col()
                .h(16.)
                .w(4.)
                .pt(16. - height)
                .child(t.meter_bar(i, i < level).size(4., height).radius(1.5)),
        );
    }
    row()
        .center_y()
        .gap(S)
        .role("img")
        .label(format!("{label}, evidence level {level} of 5"))
        .help(format!("Evidence {level} of 5: {meaning}"))
        .child(bars)
        .child(text(label).font(t.body).color(t.muted))
}

fn evidence_label(e: &Evidence) -> &'static str {
    match e.role.as_str() {
        "introduced-by" | "established-by" | "observed-in" => "Origin",
        "reported-in" | "reported-by" | "fixes" => "Report",
        "fixed-by" | "fix-commit" | "merged-by" | "earlier-fix" | "attempted-fix" => "Fix",
        "test" | "tested-by" | "validation" => "Test",
        "follow-up-to" | "follow-up" => "Follow-up",
        // Older records sometimes specify only the GitHub object type. Only
        // assign a more specific role when the curated description supports it.
        "issue" if e.label.starts_with("Follow-up") => "Follow-up",
        "issue" => "Report",
        "commit" | "pull-request" | "reviewed-pr"
            if e.label == "Pinned repair commit"
                || e.label.ends_with(" repair")
                || e.label == "Fix description and regression-test evidence" =>
        {
            "Fix"
        }
        "context" if e.label == "Change that introduced the event-timing regression" => "Origin",
        "related-issue" if e.label == "Reported rollback failure" => "Report",
        "related" | "evidence"
            if e.label
                .to_lowercase()
                .split_whitespace()
                .any(|w| matches!(w, "test" | "tests"))
                || e.label == "Repeated before/after GPU integration runs" =>
        {
            "Test"
        }
        _ => "Context",
    }
}

fn result_label(s: &State, count: usize) -> String {
    match s.picker {
        Some(tag) => {
            let noun = match (tag, count) {
                (true, 1) => "tag",
                (false, 1) => "repository",
                (true, _) => "tags",
                _ => "repositories",
            };
            if count == 0 {
                format!("No matching {noun}")
            } else {
                format!("{count} {noun}")
            }
        }
        None if s.load_error.is_some() => "Couldn’t load the catalog".into(),
        None if count == 0 && s.cases.is_empty() => "No cases yet".into(),
        None if count == 0 => "No matching cases".into(),
        None if count < s.cases.len() => format!("{count} of {} cases", s.cases.len()),
        None if count == 1 => "1 case".into(),
        None => format!("{count} cases"),
    }
}

fn empty_message(s: &State) -> String {
    if let Some(error) = &s.load_error {
        let recovery = if error.contains("unable to open database file")
            || error.contains("Permission denied")
        {
            "Check the file path and read permissions, then reopen Bugarium."
        } else {
            "Check that the file is a Bugarium catalog, then reopen Bugarium."
        };
        return format!("{error}\n\n{recovery}");
    }
    if s.cases.is_empty() {
        return "To add your first case, follow ADDING.md in the bugarium folder, then run `just browse`.".into();
    }
    match (
        !s.query.text.trim().is_empty(),
        s.filters.iter().any(|(tag, _)| !*tag),
        s.filters.iter().any(|(tag, _)| *tag),
    ) {
        (true, false, false) => "Try fewer words or clear the search.",
        (true, _, _) => "Try fewer words or change the filters.",
        (false, true, true) => {
            "No cases match these filters. Remove a tag or add another repository."
        }
        _ => "Try another repository or tag.",
    }
    .into()
}

fn segments(s: &State, t: Theme) -> El {
    let mut tabs = row()
        .padding(2.)
        .gap(2.)
        .radius(CONTROL + 2.)
        .fill(t.selected);
    for (mode, label) in [
        (None, "Cases"),
        (Some(false), "Repositories"),
        (Some(true), "Tags"),
    ] {
        let active = s.picker == mode;
        let mut tab = row()
            .key(label)
            .px(10.)
            .center()
            .py(S)
            .radius(CONTROL)
            .focus_ring(2., 0., t.link)
            .role("button")
            .label(label)
            .gap(XS)
            .child(
                icon(
                    match mode {
                        None => &BUG,
                        Some(false) => &REPO,
                        Some(true) => &TAG,
                    },
                    ICON,
                )
                .color(if active { t.ink } else { t.muted }),
            )
            .child(
                text(label)
                    .font(t.body)
                    .color(if active { t.ink } else { t.muted }),
            )
            .on_press(move |s: &mut State, tx: &mut Tx| {
                s.picker = mode;
                if s.screen != Screen::Start {
                    s.results(tx);
                    tx.focus("search", false);
                }
            });
        if let Some(tag) = mode {
            tab = tab.on_layout(move |s: &mut State, r| s.flock.filters[tag as usize] = r);
        }
        tabs = tabs.child(if active {
            t.active_segment(tab)
        } else {
            tab.hover_fill(t.hover).press_fill(t.pressed)
        });
    }
    tabs
}

fn active_filter(s: &State, tag: bool, index: usize, t: Theme) -> Option<El> {
    let name = s.options(tag).get(index)?;
    Some(
        row()
            .key(format!("clear-{tag}-{index}"))
            .gap(XS)
            .center_y()
            .px(S)
            .py(XS)
            .radius(M)
            .fill(t.selected)
            .hover_fill(t.pressed)
            .focus_ring(2., 0., t.link)
            .label(format!("Remove filter: {name}"))
            .help("Remove filter")
            .child(icon(if tag { &TAG } else { &REPO }, 14.).color(t.muted))
            .child(text(name.clone()).font(t.small).color(t.ink))
            .child(icon(&CLOSE, 13.).color(t.muted))
            .on_press(move |s: &mut State| {
                s.filters.retain(|&v| v != (tag, index));
            }),
    )
}

fn pill(label: &str, t: Theme) -> El {
    text(label.to_owned())
        .font(t.small)
        .color(t.ink)
        .wrap()
        .min_w(0.)
        .px(S)
        .py(XS)
        .radius((t.small.line_height + 2. * XS) / 2.)
        .fill(t.selected)
}

fn source_icon(url: &str) -> &'static rune::Icon {
    match url
        .trim_start_matches("https://github.com/")
        .split('/')
        .nth(2)
    {
        Some("pull") => &PR,
        Some("issues") => &ISSUE,
        Some("commit" | "commits") => &COMMIT,
        Some("blob" | "tree") => &FILE,
        _ => &LINK,
    }
}

fn link_text(label: String, url: String, t: Theme) -> El {
    let link = Link::new(0..label.len(), url).hover(LinkPaint::new().underline(t.link));
    text(label)
        .font(t.body)
        .color(t.link)
        .wrap()
        .min_w(0.)
        .link(link)
}

fn sources(c: &Case, t: Theme) -> El {
    let mut list = col()
        .w_full()
        .child(text("Sources on GitHub").font(t.heading).color(t.ink));
    for (i, e) in c.evidence.iter().enumerate() {
        let mid = S + t.body.line_height / 2.;
        let label = if e.label.is_empty() {
            e.url.clone()
        } else {
            e.label.clone()
        };
        let item =
            row()
                .w_full()
                .gap(M)
                .py(S)
                .children((c.evidence.len() > 1).then(|| {
                    let line = el().w(1.).fill(t.muted.alpha(0.3)).inert();
                    if i + 1 == c.evidence.len() {
                        line.absolute(ICON / 2., 0.).h(mid)
                    } else {
                        line.pin(
                            Some(ICON / 2.),
                            Some(if i == 0 { mid } else { 0. }),
                            None,
                            Some(0.),
                        )
                    }
                }))
                .child(
                    icon(source_icon(&e.url), ICON)
                        .color(t.muted)
                        .fill(t.page)
                        .mt((t.body.line_height - ICON) / 2.),
                )
                .child(link_text(label, e.url.clone(), t).grow(1.).on_link(
                    |_: &mut State, url, _| {
                        if url.starts_with("https://github.com/") {
                            let _ = std::process::Command::new("open").arg(url).spawn();
                        }
                    },
                ))
                .child(
                    text(evidence_label(e))
                        .font(t.small)
                        .color(t.muted)
                        .wrap()
                        .mt((t.body.line_height - t.small.line_height) / 2.),
                );
        list = list.child(item);
    }
    list
}

fn repository_actions(index: usize, t: Theme) -> El {
    let button = |key: &'static str, label: &'static str, glyph: &'static rune::Icon| {
        row()
            .key(key)
            .size(24., 24.)
            .center()
            .radius(CONTROL)
            .role("button")
            .label(label)
            .help(label)
            .hover_fill(t.hover)
            .press_fill(t.pressed)
            .focus_ring(2., 0., t.link)
            .cursor(rune::Cursor::Pointer)
            .child(icon(glyph, 15.).color(t.muted))
    };
    row()
        .gap(2.)
        .group_opacity(0., 1.)
        .child(
            button("filter-current-repo", "Filter by repository", &FILTER).on_press(
                move |s: &mut State| {
                    if let Some(repo) = s
                        .options(false)
                        .iter()
                        .position(|name| name == &s.cases[index].repo)
                    {
                        if !s.filters.contains(&(false, repo)) {
                            s.filters.push((false, repo));
                        }
                        s.selected = index;
                    }
                },
            ),
        )
        .child(
            button("open-current-repo", "Open repository on GitHub", &EXTERNAL).on_press(
                move |s: &mut State| {
                    let _ = std::process::Command::new("open")
                        .arg(format!("https://github.com/{}", s.cases[index].repo))
                        .spawn();
                },
            ),
        )
}

fn browser_view(s: &State, cx: &mut Cx<State>) -> El {
    let width = cx.window_size().0;
    let narrow = width < 780.;
    let max_sidebar = (width - 420.).clamp(220., 580.);
    let sidebar_width = s.sidebar_width.min(max_sidebar);
    let t = Theme::of(cx);
    let split = s.screen == Screen::Detail;
    let start = s.screen == Screen::Start;
    let bugs = terrarium::Colony::new(cx, split && !s.hide_bugs);
    let (query, placeholder) = match s.picker {
        None => (&s.query, "Search cases"),
        Some(false) => (&s.option_queries[0], "Search repositories"),
        Some(true) => (&s.option_queries[1], "Search tags"),
    };
    let search_height = t.content.line_height + L;
    let header_inset = 84.;
    let search = t.raised(
        row()
            .on_layout(|s: &mut State, rect| s.flock.search = rect)
            .grow(1.)
            .min_w(0.)
            .center_y()
            .gap(S)
            .px(M)
            .radius(PANEL)
            .fill(t.control)
            .child(
                icon(&SEARCH, 18.)
                    .color(t.muted)
                    .on_press(|s: &mut State, tx: &mut Tx| {
                        s.results(tx);
                        tx.focus("search", false);
                    }),
            )
            .child(
                row()
                    .center_y()
                    .gap(XS)
                    .grow(1.)
                    .min_w(0.)
                    .py(XS)
                    .children((!s.filters.is_empty()).then(|| {
                        row()
                            .key("pills")
                            .shrink()
                            .min_w(0.)
                            .justify_end()
                            .clip_rounded(0.)
                            .gap(XS)
                            .children(
                                s.filters
                                    .iter()
                                    .filter_map(|&(tag, i)| active_filter(s, tag, i, t)),
                            )
                    }))
                    .child(
                        text_input(query, t.content)
                            .key("search")
                            .label(placeholder)
                            .placeholder(placeholder, t.muted)
                            .color(t.ink)
                            .single_line()
                            .grow(1.)
                            .min_w(165.)
                            .h(search_height - S)
                            .py(XS)
                            .radius(CONTROL)
                            .fill(t.control)
                            .on_key_preview(|s: &mut State, event, tx| match event.key {
                                Key::Backspace
                                    if s.picker
                                        .map_or(&s.query, |tag| &s.option_queries[tag as usize])
                                        .text
                                        .is_empty() =>
                                {
                                    s.filters.pop().is_some()
                                }
                                Key::Escape => key(s, event, tx),
                                _ => false,
                            })
                            .on_focus_change(|s: &mut State, focused, tx| {
                                if focused && s.screen != Screen::Results {
                                    s.results(tx)
                                }
                            })
                            .on_submit(|s: &mut State, tx| s.navigate(true, tx))
                            .on_edit(|s: &mut State| match s.picker {
                                None => &mut s.query,
                                Some(tag) => &mut s.option_queries[tag as usize],
                            }),
                    ),
            ),
    );
    let search = if start {
        search.child(
            el().key("begin")
                .pin(Some(0.), Some(0.), Some(0.), Some(0.))
                .label(placeholder)
                .cursor(rune::Cursor::Text)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    if bugs.moving && !s.hide_bugs {
                        s.landing.search(tx.clock(), &mut s.flock);
                    }
                    s.results(tx);
                    tx.focus("search", false);
                }),
        )
    } else {
        search
    };
    let header = row()
        .key("header")
        .w_full()
        .justify_center()
        .px(if start || narrow { L } else { header_inset })
        .child(
            row()
                .w_full()
                .max_w(960.)
                .center_y()
                .gap(M)
                .child(segments(s, t))
                .child(search),
        );
    let root = col()
        .key("app")
        .w_full()
        .grow(1.)
        .min_h(0.)
        .fill(t.floor)
        .on_layout(|s: &mut State, rect| s.flock.bounds = rect)
        .children(start.then(|| landing::backlight(s, cx, search_height)))
        .child(if start {
            el().key("space").grow(1.)
        } else {
            el().key("space").h(if narrow { 36. } else { M })
        })
        .child(header);
    if start {
        return landing::decorate(root.child(el().key("below").grow(1.)), s, cx, search_height);
    }
    let shown = if s.picker.is_none() {
        visible(s)
    } else {
        Vec::new()
    };
    let detail_index = shown
        .iter()
        .copied()
        .find(|&i| i == s.selected)
        .or_else(|| shown.first().copied());
    let rows = col().w_full().py(M).gap(3.).growth(GrowthSpec::default());
    let mut count = shown.len();
    let listing = if s.picker == Some(true) {
        // Let Rune wrap pills at their measured widths within each virtual block.
        const BLOCK: usize = 32;
        let indices: Rc<[usize]> = s.matching_options(true).into();
        count = indices.len();
        let keys = indices.clone();
        // Each block builds 32 pills. Keep half a viewport in reserve while wrapping.
        let lines = (9. * PAGE / (width - 2. * L).clamp(200., PAGE)).ceil();
        rows.key("tag-cloud")
            .gap(S)
            .virtual_rows_version(&indices)
            .virtual_rows(
                count.div_ceil(BLOCK),
                (t.small.line_height + 2. * XS + S) * lines - S,
                move |s: &State, i| s.options(true)[keys[i * BLOCK]].as_str().into(),
                move |s: &State, i| {
                    let tags = s.options(true);
                    row().w_full().flex_wrap().gap(S).children(
                        indices[i * BLOCK..].iter().take(BLOCK).map(|&index| {
                            pill(&tags[index], t)
                                .key(tags[index].clone())
                                .hover_fill(t.pressed)
                                .focus_ring(2., 0., t.link)
                                .cursor(rune::Cursor::Pointer)
                                .on_press(move |s: &mut State, tx: &mut Tx| s.choose(index, tx))
                        }),
                    )
                },
            )
            .virtual_overscan(0.5, 0.25)
    } else if s.picker == Some(false) {
        let indices: Rc<[usize]> = s.matching_options(false).into();
        count = indices.len();
        let keys = indices.clone();
        rows.key("options")
            .virtual_rows_version(&indices)
            .virtual_rows(
                indices.len(),
                t.body.line_height + 2. * S,
                move |s: &State, i| s.options(false)[keys[i]].as_str().into(),
                move |s: &State, i| {
                    let index = indices[i];
                    let label = &s.options(false)[index];
                    t.choice(
                        row()
                            .center_y()
                            .w_full()
                            .px(M)
                            .py(S)
                            .gap(S)
                            .child(icon(&GITHUB, ICON).color(t.muted))
                            .child(text(label.clone()).font(t.body).color(t.ink).wrap()),
                        false,
                    )
                    .on_press(move |s: &mut State, tx: &mut Tx| s.choose(index, tx))
                },
            )
    } else {
        let indices: Rc<[usize]> = shown.into();
        let keys = indices.clone();
        // Indices uniquely identify immutable records, even across equal-length filters.
        let title_lines = if split || width < 780. { 2. } else { 1. };
        rows.key("case-list")
            .virtual_rows_version(&indices)
            .virtual_rows(
                indices.len(),
                t.body.line_height * title_lines + t.small.line_height + XS + 2. * S,
                move |s: &State, i| s.cases[keys[i]].id.as_str().into(),
                move |s: &State, i| {
                    let index = indices[i];
                    let c = &s.cases[index];
                    let title = text(c.title.clone()).font(t.body).color(t.ink).wrap();
                    let meta = row()
                        .gap(XS)
                        .center_y()
                        .child(icon(&GITHUB, 13.).color(t.muted))
                        .child(
                            text(c.repo.clone())
                                .font(t.small)
                                .wrap()
                                .min_w(0.)
                                .shrink()
                                .color(t.muted),
                        );
                    let idx = index;
                    t.choice(
                        col().w_full().gap(XS).px(M).py(S),
                        split && detail_index == Some(index),
                    )
                    .on_press(move |s: &mut State, tx: &mut Tx| s.choose(idx, tx))
                    .child(title)
                    .child(meta)
                },
            )
    };
    let sidebar = if split {
        col().w(sidebar_width)
    } else {
        col().w_full().max_w(PAGE + 2. * L)
    };
    let sidebar = sidebar
        .key("sidebar")
        .h_full()
        .px(L)
        .pb(S)
        .fill(t.floor)
        .child(
            col()
                .key(format!("list-{:?}", s.picker))
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .scroll_fade(rune::ScrollFade::strength(26.).blur(1.5))
                .child(listing),
        )
        .child(
            row()
                .w_full()
                .justify_center()
                .pt(S)
                .on_layout(|s: &mut State, rect| s.flock.count = rect)
                .child(text(result_label(s, count)).font(t.small).color(t.muted)),
        );

    let content = row().key("below").w_full().grow(1.).min_h(0.).pt(S);
    if !split {
        let results = root.child(content.justify_center().child(sidebar));
        return landing::search_overlay(results, s, bugs.moving);
    }
    let detail = if let Some((index, c)) =
        detail_index.and_then(|index| s.cases.get(index).map(|c| (index, c)))
    {
        let mut body = col()
            .w_full()
            .gap(L)
            .child(text(c.title.clone()).font(t.title).color(t.ink).wrap())
            .child(
                row()
                    .w_full()
                    .justify_between()
                    .gap(S)
                    .center_y()
                    .child(
                        row()
                            .key("repository")
                            .hover_group()
                            .center_y()
                            .gap(S)
                            .min_w(0.)
                            .shrink()
                            .child(github_mark())
                            .child(
                                text(c.repo.clone())
                                    .font(t.body)
                                    .color(t.muted)
                                    .min_w(0.)
                                    .shrink()
                                    .wrap(),
                            )
                            .child(repository_actions(index, t)),
                    )
                    .child(evidence_meter(&c.quality, t)),
            )
            .child(
                text(c.description.clone())
                    .font(t.content)
                    .color(t.ink)
                    .wrap(),
            )
            .child(section("Expected behavior", &c.invariant, t))
            .child(section("What could have caught it", &c.counterfactual, t));
        if !c.reproduction.is_empty() {
            body = body.child(section("How to reproduce or verify", &c.reproduction, t));
        }
        for (label, id) in &c.related {
            if let Some(index) = s.cases.iter().position(|case| &case.id == id) {
                body = body.child(
                    row()
                        .w_full()
                        .gap(S)
                        .child(icon(&RIGHT, ICON).color(t.link).mt(XS))
                        .child(
                            link_text(
                                format!(
                                    "{label}: {}{}",
                                    s.cases[index].title,
                                    match (!s.query.text.is_empty(), !s.filters.is_empty()) {
                                        (true, true) =>
                                            "\nOpening this case clears your search and filters.",
                                        (true, false) => "\nOpening this case clears your search.",
                                        (false, true) => "\nOpening this case clears your filters.",
                                        _ => "",
                                    }
                                ),
                                id.clone(),
                                t,
                            )
                            .grow(1.)
                            .py(XS)
                            .on_link(move |s: &mut State, _, tx| {
                                s.query = TextEdit::new("");
                                s.filters.clear();
                                s.picker = None;
                                s.selected = index;
                                tx.scroll_into_view(s.cases[index].id.clone());
                            }),
                        ),
                );
            }
        }
        for snippet in &c.snippets {
            let code = text(snippet.code.clone()).font(t.code).color(t.ink).wrap();
            body = body.child(
                col()
                    .w_full()
                    .gap(S)
                    .padding(M)
                    .radius(PANEL)
                    .fill(t.inset)
                    .child(
                        text(format!("{}  ·  {:.10}", snippet.path, snippet.revision))
                            .wrap()
                            .font(t.code)
                            .color(t.muted),
                    )
                    .child(code),
            );
        }
        if !c.evidence.is_empty() {
            body = body.child(sources(c, t));
        }
        if !c.tags.is_empty() {
            body = body.child(
                col()
                    .w_full()
                    .gap(S)
                    .child(text("Tags").font(t.heading).color(t.ink))
                    .child(
                        row()
                            .w_full()
                            .flex_wrap()
                            .gap(XS)
                            .children(c.tags.iter().map(|tag| pill(tag, t))),
                    ),
            );
        }
        body.child(
            text(format!("Case ID: {}", c.id))
                .wrap()
                .font(t.code)
                .color(t.muted),
        )
    } else {
        col()
            .w_full()
            .grow(1.0)
            .center()
            .gap(M)
            .child(text(empty_message(s)).wrap().font(t.content).color(t.muted))
    };
    let detail = t.canvas(
        col()
            .key("canvas")
            .on_layout(|s: &mut State, rect| s.flock.page = rect)
            .grow(1.0)
            .h_full()
            .min_w(0.0)
            .min_h(0.0)
            .fill(t.page)
            .radius(PANEL)
            .child(
                col()
                    .key(format!("detail-{detail_index:?}"))
                    .w_full()
                    .h_full()
                    .py(XXL)
                    .px(XXL + M)
                    .clip_rounded(PANEL)
                    .scroll(ScrollSpec::default())
                    .child(row().w_full().justify_center().child(detail.max_w(PAGE))),
            ),
    );
    let toggle_label = if s.sidebar_hidden {
        "Show sidebar"
    } else {
        "Hide sidebar"
    };
    let toggle = row()
        .key("sidebar-toggle")
        .absolute(S, XXL + (t.title.line_height - 28.) / 2.)
        .size(28., 28.)
        .center()
        .radius(CONTROL)
        .hover_fill(t.hover)
        .press_fill(t.pressed)
        .focus_ring(2., 0., t.link)
        .role("button")
        .label(toggle_label)
        .help(toggle_label)
        .hover_group()
        .child(icon(&SIDEBAR, ICON).color(t.muted).group_opacity(0.75, 1.))
        .on_press(|s: &mut State, tx: &mut Tx| {
            s.sidebar_hidden = !s.sidebar_hidden;
            if !s.sidebar_hidden
                && let Some(case) = s.cases.get(s.selected)
            {
                tx.scroll_into_view(case.id.clone());
            }
            tx.motion(rune::Spring::new(0.32, 0.));
        });
    let divider = row()
        .key("sidebar-resize")
        .w(12.)
        .h_full()
        .pin(None, Some(0.), Some(0.), None)
        .center()
        .cursor(rune::Cursor::ResizeEw)
        .hover_group()
        .child(
            el().size(3., 44.)
                .radius(1.5)
                .fill(t.muted)
                .group_opacity(0., 0.48),
        )
        .on_drag(move |s: &mut State, d: &mut rune::Drag, _| {
            if d.phase == rune::Phase::Down {
                d.data = sidebar_width;
            }
            s.sidebar_width = if d.cancelled {
                d.data
            } else {
                (d.data + d.dx).clamp(220., max_sidebar)
            };
        });
    let sidebar = sidebar.child(divider);
    let browser = root.child(
        content
            .pr(L)
            .child(sidebar.hidden(s.sidebar_hidden))
            .pl(if s.sidebar_hidden { L } else { 0. })
            .child(detail.child(toggle)),
    );
    s.flock.overlay(browser, bugs)
}

fn section(label: &str, value: &str, t: Theme) -> El {
    col()
        .w_full()
        .gap(S)
        .child(text(label.to_owned()).font(t.heading).color(t.ink))
        .child(text(value.to_string()).font(t.content).color(t.ink).wrap())
}

fn demo_state() -> State {
    State {
        cases: demo(),
        screen: Screen::Detail,
        sidebar_width: 328.,
        sidebar_hidden: false,
        index: Default::default(),
        picker: None,
        option_queries: std::array::from_fn(|_| TextEdit::new("")),
        query: TextEdit::new(""),
        filters: vec![],
        selected: 0,
        hide_bugs: false,
        landing: Default::default(),
        flock: Default::default(),
        load_error: None,
    }
}

fn filtered_state() -> State {
    State {
        query: TextEdit::new("focus"),
        selected: 1,
        ..demo_state()
    }
}

fn empty_state() -> State {
    State {
        query: TextEdit::new("nothing matches"),
        ..demo_state()
    }
}

fn key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if s.screen == Screen::Start {
        return false;
    }
    match ev.key {
        Key::Down => {
            s.navigate(true, tx);
            true
        }
        Key::Up => {
            s.navigate(false, tx);
            true
        }
        Key::Escape => {
            tx.blur();
            if s.screen == Screen::Detail {
                s.results(tx)
            } else {
                s.screen = Screen::Start;
                s.landing.entered(tx.clock());
                tx.motion(rune::Spring::new(0.45, 0.));
            }
            true
        }
        _ => false,
    }
}

fn initial_state() -> State {
    let path = rune::extra_args()
        .first()
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("BUGARIUM_DB").map(PathBuf::from))
        .unwrap_or_else(|| {
            let manifest = std::env::var_os("BUGARIUM_MANIFEST_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")));
            manifest.join("../bugarium.sqlite")
        });
    let hide_bugs = preferences::hidden();
    match State::load(&path) {
        Ok(cases) => State {
            screen: Screen::Start,
            sidebar_width: 328.,
            sidebar_hidden: false,
            index: Default::default(),
            landing: Default::default(),
            flock: Default::default(),
            hide_bugs,
            cases,
            picker: None,
            option_queries: std::array::from_fn(|_| TextEdit::new("")),
            query: TextEdit::new(""),
            filters: vec![],
            selected: 0,
            load_error: None,
        },
        Err(error) => State {
            screen: Screen::Detail,
            sidebar_width: 328.,
            sidebar_hidden: false,
            index: Default::default(),
            landing: Default::default(),
            flock: Default::default(),
            hide_bugs,
            cases: Vec::new(),
            picker: None,
            option_queries: std::array::from_fn(|_| TextEdit::new("")),
            query: TextEdit::new(""),
            filters: vec![],
            selected: 0,
            load_error: Some(error),
        },
    }
}

fn main() {
    // Cargo launches have no app bundle. Leave packaged icons to macOS for tinted and clear styles.
    #[cfg(target_os = "macos")]
    if !std::env::current_exe().is_ok_and(|exe| {
        exe.parent()
            .is_some_and(|dir| dir.ends_with("Contents/MacOS"))
    }) && let Err(err) = rune::set_app_icon(include_bytes!("../art/Bugarium.icns").to_vec())
    {
        eprintln!("Could not set the Bugarium Dock icon: {err}");
    }

    let app_view = move |s: &State, cx: &mut Cx<State>| {
        let root = browser_view(s, cx);
        if s.screen != Screen::Detail {
            return col().w_full().h_full().child(root);
        }
        let t = Theme::of(cx);
        let bugs = terrarium::Colony::new(cx, !s.hide_bugs);
        let status = row()
            .w_full()
            .center_y()
            .px(L)
            .gap(M)
            .child(el().grow(1.))
            .child(
                text(if bugs.visible {
                    "Hide critters"
                } else {
                    "Show critters"
                })
                .key("toggle-critters")
                .font(t.small)
                .color(t.muted)
                .px(S)
                .py(XS)
                .radius(CONTROL)
                .hover_fill(t.hover)
                .focus_ring(2., 0., t.link)
                .on_press(|s: &mut State| {
                    s.hide_bugs = !s.hide_bugs;
                    preferences::save(s.hide_bugs);
                    if s.hide_bugs {
                        s.flock.reset();
                    }
                }),
            );
        col()
            .w_full()
            .h_full()
            .fill(t.floor)
            .child(root)
            .child(status)
    };
    let spec = AppSpec::<State> {
        poll: Some(landing::poll),
        on_key: Some(key),
        ..AppSpec::new("Bugarium", (1080.0, 760.0), initial_state, app_view)
    };
    App::new(spec)
        .playground(
            Playground::<State>::new()
                .enabled(true)
                .story(
                    Story::new("Terrarium/Meet the bugs", demo_state, terrarium::gallery)
                        .stage(Stage::Fill),
                )
                .story(
                    Story::new(
                        "Browser/Repository picker",
                        || State {
                            screen: Screen::Results,
                            picker: Some(false),
                            ..demo_state()
                        },
                        browser_view,
                    )
                    .stage(Stage::Fill),
                )
                .story(
                    Story::new(
                        "Browser/Tag picker",
                        || State {
                            screen: Screen::Results,
                            picker: Some(true),
                            ..demo_state()
                        },
                        browser_view,
                    )
                    .stage(Stage::Fill),
                )
                .story(
                    Story::new("Browser/Case detail", demo_state, browser_view).stage(Stage::Fill),
                )
                .story(
                    Story::new("Browser/Search results", filtered_state, browser_view)
                        .stage(Stage::Fill),
                )
                .story(
                    Story::new("Browser/Empty state", empty_state, browser_view).stage(Stage::Fill),
                )
                .story(
                    Story::new(
                        "Browser/Empty catalog",
                        || State {
                            cases: vec![],
                            ..demo_state()
                        },
                        browser_view,
                    )
                    .stage(Stage::Fill),
                )
                .story(
                    Story::new(
                        "Browser/Load error",
                        || State {
                            cases: vec![],
                            load_error: Some("Permission denied".into()),
                            ..demo_state()
                        },
                        browser_view,
                    )
                    .stage(Stage::Fill),
                ),
        )
        .run();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_labels_describe_the_role_of_the_link() {
        for (role, label, expected) in [
            ("introduced-by", "", "Origin"),
            ("reported-in", "", "Report"),
            ("pull-request", "Performance regression repair", "Fix"),
            ("evidence", "Regression test commit", "Test"),
            (
                "pull-request",
                "Pull request and regression context",
                "Context",
            ),
            ("issue", "Follow-up issue linked by repair", "Follow-up"),
            ("unknown", "", "Context"),
        ] {
            let e = Evidence {
                role: role.into(),
                url: String::new(),
                label: label.into(),
            };
            assert_eq!(evidence_label(&e), expected);
        }
    }

    #[test]
    fn counts_and_recovery_follow_the_current_state() {
        let mut s = demo_state();
        assert_eq!(result_label(&s, 2), "2 cases");
        assert_eq!(result_label(&s, 1), "1 of 2 cases");
        s.cases.truncate(1);
        assert_eq!(result_label(&s, 1), "1 case");
        s.query = TextEdit::new("absent");
        assert_eq!(result_label(&s, 0), "No matching cases");
        assert!(empty_message(&s).contains("search"));
        s.cases.clear();
        assert_eq!(result_label(&s, 0), "No cases yet");
        s.load_error = Some("Permission denied".into());
        assert_eq!(result_label(&s, 0), "Couldn’t load the catalog");
        assert!(empty_message(&s).contains("Permission denied"));
    }

    #[test]
    fn option_search_keeps_catalog_indices_and_case_query() {
        let mut s = filtered_state();
        let before = visible(&s);
        for tag in [false, true] {
            let label = s.options(tag)[1].to_uppercase();
            s.option_queries[tag as usize] = TextEdit::new(&label);
            assert_eq!(s.matching_options(tag).first(), Some(&1));
        }
        assert_eq!(visible(&s), before);
    }

    #[test]
    fn filters_search_case_text_and_tags() {
        let mut state = demo_state();
        state.query = TextEdit::new("focus");
        assert_eq!(visible(&state), [1]);
        state.query = TextEdit::new("dimension:scroll");
        assert_eq!(visible(&state), [0]);
    }

    #[test]
    fn repository_and_tag_filters_compose() {
        let mut state = demo_state();
        let repo = repositories(&state.cases)
            .iter()
            .position(|s| s == "rune/runtime")
            .unwrap();
        state.filters.push((false, repo));
        assert_eq!(visible(&state), [0]);
        let tag = tags(&state.cases)
            .iter()
            .position(|s| s == "dimension:focus")
            .unwrap();
        state.filters.push((true, tag));
        assert!(visible(&state).is_empty());
        state.filters.push((false, 1));
        assert_eq!(visible(&state), [1]);
        state.filters.push((true, 2));
        assert!(visible(&state).is_empty());
    }
}
