use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use ratatui::{
    backend::{Backend, CrosstermBackend},
    crossterm::{
        event::{self, Event, KeyCode, KeyEventKind, KeyModifiers},
        execute,
        terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
    },
    layout::{Constraint, Layout, Rect},
    style::{Color, Style},
    text::{Line, Span, Text},
    widgets::{Block, List, ListItem, ListState, Paragraph, Wrap},
    Frame, Terminal,
};

/// Folder that holds all the workshop mod folders (one per workshop id).
const DEFAULT_CONTENT_ROOT: &str =
    r"C:\Program Files (x86)\Steam\steamapps\workshop\content\394360";
const MAX_RESULTS: usize = 500;

struct Entry {
    key: String,
    value: String,
    value_lc: String,
    file: PathBuf,
}

struct ModInfo {
    name: String,
    path: PathBuf,
}

#[derive(PartialEq)]
enum Screen {
    Config,
    Search,
}

#[derive(PartialEq, Clone, Copy)]
enum ConfigFocus {
    Content,
    Mod,
    Source,
    Target,
}

struct App {
    screen: Screen,

    // config screen
    content_path: String,
    mods: Vec<ModInfo>,
    mod_idx: usize,
    mod_list_state: ListState,
    languages: Vec<String>,
    source_idx: usize,
    target_idx: usize,
    focus: ConfigFocus,
    config_error: Option<String>,

    // search screen
    mod_root: PathBuf,
    mod_name: String,
    source_lang: String,
    target_lang: String,
    source_entries: Vec<Entry>,
    target_by_key: HashMap<String, Entry>,
    query: String,
    results: Vec<usize>,
    total_matches: usize,
    list_state: ListState,
}

impl App {
    fn new() -> Self {
        let mut app = App {
            screen: Screen::Config,
            content_path: DEFAULT_CONTENT_ROOT.to_string(),
            mods: Vec::new(),
            mod_idx: 0,
            mod_list_state: ListState::default(),
            languages: Vec::new(),
            source_idx: 0,
            target_idx: 0,
            focus: ConfigFocus::Content,
            config_error: None,
            mod_root: PathBuf::new(),
            mod_name: String::new(),
            source_lang: String::new(),
            target_lang: String::new(),
            source_entries: Vec::new(),
            target_by_key: HashMap::new(),
            query: String::new(),
            results: Vec::new(),
            total_matches: 0,
            list_state: ListState::default(),
        };
        app.rescan_mods();
        app
    }

    /// Scan the content folder for mods (folders containing a `descriptor.mod`).
    fn rescan_mods(&mut self) {
        let root = PathBuf::from(self.content_path.trim());
        let mut mods = Vec::new();
        if let Ok(rd) = fs::read_dir(&root) {
            for entry in rd.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    if let Some(name) = read_mod_name(&path) {
                        mods.push(ModInfo { name, path });
                    }
                }
            }
        }
        mods.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        self.mods = mods;
        self.mod_idx = 0;
        if self.mods.is_empty() {
            self.mod_list_state.select(None);
            self.config_error = Some(format!(
                "no mods (with descriptor.mod) found in {}",
                root.display()
            ));
            self.languages.clear();
        } else {
            self.mod_list_state.select(Some(0));
            self.config_error = None;
            self.rescan_languages();
        }
    }

    /// Detect available languages for the currently selected mod.
    fn rescan_languages(&mut self) {
        if self.mods.is_empty() {
            self.languages.clear();
            return;
        }
        let loc_root = self.mods[self.mod_idx].path.join("localisation");
        self.languages = detect_languages(&loc_root);
        let last = self.languages.len().saturating_sub(1);
        self.source_idx = index_of(&self.languages, "english").unwrap_or(0).min(last);
        self.target_idx = index_of(&self.languages, "russian").unwrap_or(0).min(last);
    }

    fn cycle_focus(&mut self, forward: bool) {
        use ConfigFocus::*;
        self.focus = if forward {
            match self.focus {
                Content => Mod,
                Mod => Source,
                Source => Target,
                Target => Content,
            }
        } else {
            match self.focus {
                Content => Target,
                Mod => Content,
                Source => Mod,
                Target => Source,
            }
        };
    }

    fn move_mod(&mut self, delta: i32) {
        if self.mods.is_empty() {
            return;
        }
        let last = self.mods.len() as i32 - 1;
        self.mod_idx = (self.mod_idx as i32 + delta).clamp(0, last) as usize;
        self.mod_list_state.select(Some(self.mod_idx));
        self.rescan_languages();
    }

    fn move_lang(&mut self, delta: i32) {
        if self.languages.is_empty() {
            return;
        }
        let last = self.languages.len() - 1;
        let idx = match self.focus {
            ConfigFocus::Source => &mut self.source_idx,
            ConfigFocus::Target => &mut self.target_idx,
            _ => return,
        };
        if delta < 0 {
            *idx = idx.saturating_sub(1);
        } else {
            *idx = (*idx + 1).min(last);
        }
    }

    /// Build indexes for the chosen mod + languages and switch to search.
    fn start_search(&mut self) {
        if self.mods.is_empty() {
            self.config_error = Some("no mod selected".into());
            return;
        }
        if self.languages.is_empty() {
            self.config_error = Some("selected mod has no localisation files".into());
            return;
        }
        let mod_info = &self.mods[self.mod_idx];
        let loc_root = mod_info.path.join("localisation");

        self.source_lang = self.languages[self.source_idx].clone();
        self.target_lang = self.languages[self.target_idx].clone();
        self.source_entries = build_index(&loc_root, &self.source_lang);
        self.target_by_key = build_index(&loc_root, &self.target_lang)
            .into_iter()
            .map(|e| (e.key.clone(), e))
            .collect();
        self.mod_root = mod_info.path.clone();
        self.mod_name = mod_info.name.clone();
        self.query.clear();
        self.screen = Screen::Search;
        self.update_results();
    }

    fn update_results(&mut self) {
        let needle = self.query.to_lowercase();
        let mut results = Vec::new();
        let mut total = 0usize;
        for (i, e) in self.source_entries.iter().enumerate() {
            if needle.is_empty() || e.value_lc.contains(&needle) {
                total += 1;
                if results.len() < MAX_RESULTS {
                    results.push(i);
                }
            }
        }
        self.total_matches = total;
        self.results = results;
        self.list_state
            .select(if self.results.is_empty() { None } else { Some(0) });
    }

    fn select(&mut self, delta: i32) {
        if self.results.is_empty() {
            return;
        }
        let last = self.results.len() as i32 - 1;
        let cur = self.list_state.selected().unwrap_or(0) as i32;
        self.list_state.select(Some((cur + delta).clamp(0, last) as usize));
    }
}

fn main() -> io::Result<()> {
    let mut app = App::new();

    // Restore the terminal even if we panic mid-render.
    let original_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), LeaveAlternateScreen);
        original_hook(info);
    }));

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let mut terminal = Terminal::new(CrosstermBackend::new(stdout))?;

    let res = run(&mut terminal, &mut app);

    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;

    res
}

fn run<B: Backend>(terminal: &mut Terminal<B>, app: &mut App) -> io::Result<()>
where
    io::Error: From<B::Error>,
{
    loop {
        terminal.draw(|f| match app.screen {
            Screen::Config => render_config(f, app),
            Screen::Search => render_search(f, app),
        })?;

        let Event::Key(key) = event::read()? else {
            continue;
        };
        if key.kind != KeyEventKind::Press {
            continue;
        }
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            return Ok(());
        }

        match app.screen {
            Screen::Config => {
                if handle_config_key(app, key.code) {
                    return Ok(());
                }
            }
            Screen::Search => handle_search_key(app, key.code),
        }
    }
}

/// Returns true if the app should quit.
fn handle_config_key(app: &mut App, code: KeyCode) -> bool {
    match code {
        KeyCode::Esc => return true,
        KeyCode::Tab => app.cycle_focus(true),
        KeyCode::BackTab => app.cycle_focus(false),
        KeyCode::Up => match app.focus {
            ConfigFocus::Content => {}
            ConfigFocus::Mod => app.move_mod(-1),
            _ => app.move_lang(-1),
        },
        KeyCode::Down => match app.focus {
            ConfigFocus::Content => {}
            ConfigFocus::Mod => app.move_mod(1),
            _ => app.move_lang(1),
        },
        KeyCode::Enter => {
            if app.focus == ConfigFocus::Content {
                app.rescan_mods();
                if !app.mods.is_empty() {
                    app.focus = ConfigFocus::Mod;
                }
            } else {
                app.start_search();
            }
        }
        KeyCode::Char(c) if app.focus == ConfigFocus::Content => app.content_path.push(c),
        KeyCode::Backspace if app.focus == ConfigFocus::Content => {
            app.content_path.pop();
        }
        _ => {}
    }
    false
}

fn handle_search_key(app: &mut App, code: KeyCode) {
    match code {
        KeyCode::Esc => app.screen = Screen::Config,
        KeyCode::Up => app.select(-1),
        KeyCode::Down => app.select(1),
        KeyCode::PageUp => app.select(-10),
        KeyCode::PageDown => app.select(10),
        KeyCode::Char(c) => {
            app.query.push(c);
            app.update_results();
        }
        KeyCode::Backspace => {
            app.query.pop();
            app.update_results();
        }
        _ => {}
    }
}

fn render_config(f: &mut Frame, app: &mut App) {
    let chunks = Layout::vertical([
        Constraint::Length(3), // title
        Constraint::Length(3), // content path
        Constraint::Min(5),    // mod list
        Constraint::Length(8), // languages
        Constraint::Length(1), // footer
    ])
    .split(f.area());

    let title = Paragraph::new("HOI4 Mod Translator — Setup")
        .style(Style::new().fg(Color::Cyan).bold())
        .block(Block::bordered());
    f.render_widget(title, chunks[0]);

    let path = Paragraph::new(app.content_path.as_str()).block(
        Block::bordered()
            .title("Content path (folder of workshop mods) — Enter to scan")
            .border_style(focus_style(app.focus == ConfigFocus::Content)),
    );
    f.render_widget(path, chunks[1]);

    // Mod list (scrollable).
    let mod_items: Vec<ListItem> = app
        .mods
        .iter()
        .map(|m| ListItem::new(m.name.clone()))
        .collect();
    let mod_focused = app.focus == ConfigFocus::Mod;
    let mod_list = List::new(mod_items)
        .block(
            Block::bordered()
                .title(format!("Mod ({})", app.mods.len()))
                .border_style(focus_style(mod_focused)),
        )
        .highlight_style(
            Style::new()
                .fg(Color::Black)
                .bg(if mod_focused { Color::Yellow } else { Color::Gray }),
        )
        .highlight_symbol("▶ ");
    f.render_stateful_widget(mod_list, chunks[2], &mut app.mod_list_state);

    let cols =
        Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)]).split(chunks[3]);
    render_lang_list(
        f,
        cols[0],
        "Source language (from)",
        &app.languages,
        app.source_idx,
        app.focus == ConfigFocus::Source,
    );
    render_lang_list(
        f,
        cols[1],
        "Target language (to)",
        &app.languages,
        app.target_idx,
        app.focus == ConfigFocus::Target,
    );

    let footer = match &app.config_error {
        Some(err) => Line::from(Span::styled(err.clone(), Style::new().fg(Color::Red))),
        None => Line::from(vec![
            Span::styled("Tab", Style::new().fg(Color::Yellow)),
            Span::raw(" switch  "),
            Span::styled("↑↓", Style::new().fg(Color::Yellow)),
            Span::raw(" choose  "),
            Span::styled("Enter", Style::new().fg(Color::Yellow)),
            Span::raw(" scan content / start  "),
            Span::styled("Esc", Style::new().fg(Color::Yellow)),
            Span::raw(" quit"),
        ]),
    };
    f.render_widget(Paragraph::new(footer), chunks[4]);
}

fn render_lang_list(
    f: &mut Frame,
    area: Rect,
    title: &str,
    langs: &[String],
    selected: usize,
    focused: bool,
) {
    let items: Vec<ListItem> = langs
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let marker = if i == selected { "▶ " } else { "  " };
            let mut style = Style::new();
            if i == selected {
                style = style
                    .fg(Color::Black)
                    .bg(if focused { Color::Yellow } else { Color::Gray });
            }
            ListItem::new(format!("{marker}{l}")).style(style)
        })
        .collect();
    let list = List::new(items).block(
        Block::bordered()
            .title(title)
            .border_style(focus_style(focused)),
    );
    f.render_widget(list, area);
}

fn render_search(f: &mut Frame, app: &mut App) {
    let chunks = Layout::vertical([
        Constraint::Length(3),
        Constraint::Min(5),
        Constraint::Length(1),
    ])
    .split(f.area());

    let query_title = format!(
        "query  ({} · {} → {})",
        app.mod_name, app.source_lang, app.target_lang
    );
    let query = Paragraph::new(Line::from(vec![
        Span::raw(app.query.as_str()),
        Span::styled("▏", Style::new().fg(Color::Cyan)),
    ]))
    .block(
        Block::bordered()
            .title(query_title)
            .border_style(Style::new().fg(Color::Cyan)),
    );
    f.render_widget(query, chunks[0]);

    let body =
        Layout::horizontal([Constraint::Percentage(38), Constraint::Percentage(62)]).split(chunks[1]);

    let items: Vec<ListItem> = app
        .results
        .iter()
        .map(|&i| ListItem::new(app.source_entries[i].key.clone()))
        .collect();
    let list = List::new(items)
        .block(Block::bordered().title("matches"))
        .highlight_style(Style::new().fg(Color::Black).bg(Color::Yellow))
        .highlight_symbol("▶ ");
    f.render_stateful_widget(list, body[0], &mut app.list_state);

    let detail = build_detail(app);
    f.render_widget(
        Paragraph::new(detail)
            .wrap(Wrap { trim: false })
            .block(Block::bordered().title("translation")),
        body[1],
    );

    let status = if app.total_matches > app.results.len() {
        format!(
            "{} matches (showing first {})  ·  ↑↓ select  ·  type to filter  ·  Esc back  ·  Ctrl+C quit",
            app.total_matches,
            app.results.len()
        )
    } else {
        format!(
            "{} matches  ·  ↑↓ select  ·  type to filter  ·  Esc back  ·  Ctrl+C quit",
            app.total_matches
        )
    };
    f.render_widget(
        Paragraph::new(status).style(Style::new().fg(Color::DarkGray)),
        chunks[2],
    );
}

fn build_detail(app: &App) -> Text<'static> {
    let Some(sel) = app.list_state.selected() else {
        return Text::from("no match");
    };
    let Some(&idx) = app.results.get(sel) else {
        return Text::from("no match");
    };
    let e = &app.source_entries[idx];

    let mut lines = vec![
        Line::from(Span::styled(
            e.key.clone(),
            Style::new().fg(Color::Cyan).bold(),
        )),
        Line::from(""),
        Line::from(Span::styled(
            format!("{}:", app.source_lang),
            Style::new().fg(Color::Green).bold(),
        )),
    ];
    lines.extend(unescape(&e.value).lines().map(|l| Line::from(l.to_string())));
    lines.push(Line::from(Span::styled(
        format!("[{}]", display_path(&e.file, &app.mod_root)),
        Style::new().fg(Color::DarkGray),
    )));
    lines.push(Line::from(""));

    match app.target_by_key.get(&e.key) {
        Some(t) => {
            lines.push(Line::from(Span::styled(
                format!("{}:", app.target_lang),
                Style::new().fg(Color::Magenta).bold(),
            )));
            lines.extend(unescape(&t.value).lines().map(|l| Line::from(l.to_string())));
            lines.push(Line::from(Span::styled(
                format!("[{}]", display_path(&t.file, &app.mod_root)),
                Style::new().fg(Color::DarkGray),
            )));
        }
        None => lines.push(Line::from(Span::styled(
            format!("<no {} translation>", app.target_lang),
            Style::new().fg(Color::Red),
        ))),
    }
    Text::from(lines)
}

fn focus_style(focused: bool) -> Style {
    if focused {
        Style::new().fg(Color::Yellow)
    } else {
        Style::new().fg(Color::DarkGray)
    }
}

fn index_of(langs: &[String], name: &str) -> Option<usize> {
    langs.iter().position(|l| l == name)
}

/// Turn HOI4's literal `\n` escapes into real newlines for nicer display.
fn unescape(value: &str) -> String {
    value.replace("\\n", "\n")
}

/// Read the mod's display name from `descriptor.mod` (`name="..."`).
fn read_mod_name(mod_dir: &Path) -> Option<String> {
    let content = fs::read_to_string(mod_dir.join("descriptor.mod")).ok()?;
    for line in content.lines() {
        if let Some(rest) = line.trim().strip_prefix("name=") {
            let name = rest.trim().trim_matches('"').trim();
            if !name.is_empty() {
                return Some(name.to_string());
            }
        }
    }
    None
}

fn detect_languages(loc_root: &Path) -> Vec<String> {
    let mut files = Vec::new();
    let _ = collect_yml_files(loc_root, &mut files);
    let mut langs = BTreeSet::new();
    for f in &files {
        if let Some(name) = f.file_name().and_then(|n| n.to_str()) {
            if let Some(stem) = name.strip_suffix(".yml") {
                if let Some(pos) = stem.rfind("_l_") {
                    let lang = &stem[pos + 3..];
                    if !lang.is_empty() {
                        langs.insert(lang.to_string());
                    }
                }
            }
        }
    }
    langs.into_iter().collect()
}

fn build_index(loc_root: &Path, lang: &str) -> Vec<Entry> {
    let suffix = format!("_l_{lang}.yml");
    let mut files = Vec::new();
    let _ = collect_yml_files(loc_root, &mut files);
    let mut entries = Vec::new();
    for f in &files {
        let Some(name) = f.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.ends_with(&suffix) {
            for (key, value) in parse_yml(f) {
                let value_lc = value.to_lowercase();
                entries.push(Entry {
                    key,
                    value,
                    value_lc,
                    file: f.clone(),
                });
            }
        }
    }
    entries
}

fn collect_yml_files(dir: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let ft = entry.file_type()?;
        if ft.is_dir() {
            collect_yml_files(&path, out)?;
        } else if ft.is_file() && path.extension().and_then(|e| e.to_str()) == Some("yml") {
            out.push(path);
        }
    }
    Ok(())
}

fn parse_yml(path: &Path) -> Vec<(String, String)> {
    let content = match fs::read_to_string(path) {
        Ok(s) => s,
        Err(_) => return Vec::new(),
    };
    let content = content.strip_prefix('\u{feff}').unwrap_or(&content);

    let mut out = Vec::new();
    for raw_line in content.lines() {
        let line = raw_line.trim_start();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some(colon) = line.find(':') else {
            continue;
        };
        let key = &line[..colon];
        if key.is_empty()
            || !key
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
        {
            continue;
        }
        let after_colon = &line[colon + 1..];
        let after_version = after_colon.trim_start_matches(|c: char| c.is_ascii_digit());
        let after_ws = after_version.trim_start();
        let Some(first_quote) = after_ws.find('"') else {
            continue;
        };
        let rest = &after_ws[first_quote + 1..];
        let Some(last_quote) = rest.rfind('"') else {
            continue;
        };
        out.push((key.to_string(), rest[..last_quote].to_string()));
    }
    out
}

fn display_path(path: &Path, root: &Path) -> String {
    path.strip_prefix(root)
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| path.display().to_string())
}
