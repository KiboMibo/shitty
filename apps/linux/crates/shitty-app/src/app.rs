//! Application state and the iced daemon wiring: windows, tabs, panes,
//! overlays, and the message bus every UI module plugs into.

use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use iced::widget::{Stack, column, container, row};
use iced::{Element, Event, Length, Point, Rectangle, Size, Subscription, Task, Theme, window};
use shitty_config::{BookmarkShelf, ColorScheme, ConfigStore, ShittyConfig, schemes};
use shitty_term_gpu::atlas::{FontSystem, GlyphAtlas};
use shitty_term_gpu::metrics::{CellMetrics, grid_size};
use shitty_term_gpu::theme::TerminalTheme;
use shitty_vt::{KeyEvent, Session, SessionEvent, TerminalSnapshot, process_cwd, process_name};

use crate::action::{self, Action, Chord, RemapTable};
use crate::cli::Cli;
use crate::ipc;
use crate::pane_tree::{self, PaneId, PaneTree};
use crate::theme::{Chrome, SystemPrefs};
use crate::{a11y, portal, terminal, ui};

pub const VERSION: &str = env!("SHITTY_VERSION");

/// One terminal pane: a live session plus the picture the renderer draws.
pub struct Pane {
    pub id: PaneId,
    pub session: Session,
    pub snapshot: TerminalSnapshot,
    pub input: shitty_term_gpu::InputState,
    pub title: String,
    pub exited: Option<i32>,
    pub bell_until: Option<Instant>,
}

pub struct Tab {
    pub id: u64,
    /// A user rename wins over the VT title.
    pub title: Option<String>,
    pub tree: PaneTree,
    pub focused: PaneId,
    pub bookmark: Option<u64>,
    pub folder: String,
}

#[derive(Clone)]
pub enum Overlay {
    Palette(ui::palette::State),
    Snippets(ui::snippets::State),
}

pub struct TerminalWindow {
    pub tabs: Vec<Tab>,
    pub active: usize,
    /// Per-window zoom, starts at config.fontsize.
    pub font_size: u32,
    pub fonts: Arc<Mutex<FontSystem>>,
    pub metrics: CellMetrics,
    pub inner_size: Size,
    pub scale: f32,
    pub sidebar: ui::sidebar::State,
    pub panes: BTreeMap<PaneId, Pane>,
    /// Last layout, for input hit-testing.
    pub pane_rects: BTreeMap<PaneId, Rectangle>,
    pub dividers: Vec<pane_tree::Divider>,
    pub fullscreen: bool,
    pub overlay: Option<Overlay>,
    pub blink_on: bool,
    pub focused: bool,
    pub hover_link: Option<(u16, u16)>,
    pub position: Point,
}

impl TerminalWindow {
    pub fn tab(&self) -> &Tab {
        &self.tabs[self.active]
    }

    pub fn tab_mut(&mut self) -> &mut Tab {
        &mut self.tabs[self.active]
    }

    pub fn focused_pane(&self) -> Option<&Pane> {
        self.panes.get(&self.tab().focused)
    }

    pub fn focused_pane_mut(&mut self) -> Option<&mut Pane> {
        let id = self.tab().focused;
        self.panes.get_mut(&id)
    }

    /// User rename > VT title > process name (titleFallback=process) >
    /// config.title > "Shitty".
    pub fn display_title(&self, config: &ShittyConfig) -> String {
        let tab = self.tab();
        if let Some(name) = &tab.title {
            return name.clone();
        }
        if let Some(pane) = self.panes.get(&tab.focused) {
            if !pane.title.is_empty() {
                return pane.title.clone();
            }
            if config.title_fallback == shitty_config::TitleFallback::Process
                && let Some(pid) = pane.session.foreground_pid()
                && let Some(name) = process_name(pid)
            {
                return name;
            }
        }
        config.title.clone().unwrap_or_else(|| "Shitty".into())
    }
}

/// The quick-terminal companion this process owns, if any. Drop kills it.
pub struct QuickHandle {
    pub child: Option<std::process::Child>,
    pub registered: bool,
}

impl Default for QuickHandle {
    fn default() -> Self {
        Self { child: None, registered: false }
    }
}

impl Drop for QuickHandle {
    fn drop(&mut self) {
        if let Some(child) = &mut self.child {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// A std receiver as a Hash-able subscription token (`run_with` needs Hash).
#[derive(Clone)]
pub struct Rx<T> {
    id: u64,
    rx: Arc<Mutex<mpsc::Receiver<T>>>,
}

impl<T> Rx<T> {
    pub fn new(rx: mpsc::Receiver<T>) -> Self {
        Self { id: next_id(), rx: Arc::new(Mutex::new(rx)) }
    }

    pub fn drain(&self) -> Vec<T> {
        self.rx.lock().unwrap().try_iter().collect()
    }
}

impl<T> Hash for Rx<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

/// Panes register their event receiver here at spawn; one subscription
/// drains them all.
#[derive(Clone)]
pub struct PtyRegistry {
    id: u64,
    inner: Arc<Mutex<BTreeMap<PaneId, mpsc::Receiver<SessionEvent>>>>,
}

impl Default for PtyRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl Hash for PtyRegistry {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

impl PtyRegistry {
    pub fn new() -> Self {
        Self { id: next_id(), inner: Arc::new(Mutex::new(BTreeMap::new())) }
    }

    pub fn insert(&self, id: PaneId, rx: mpsc::Receiver<SessionEvent>) {
        self.inner.lock().unwrap().insert(id, rx);
    }

    pub fn remove(&self, id: PaneId) {
        self.inner.lock().unwrap().remove(&id);
    }

    pub fn drain(&self) -> Vec<(PaneId, SessionEvent)> {
        let mut guard = self.inner.lock().unwrap();
        let mut out = Vec::new();
        for (id, rx) in guard.iter_mut() {
            for event in rx.try_iter() {
                out.push((*id, event));
            }
        }
        out
    }
}

static COUNTER: AtomicU64 = AtomicU64::new(1);

pub fn next_id() -> u64 {
    COUNTER.fetch_add(1, Ordering::Relaxed)
}

/// A transient error/status line (bookmarks.toml failures, portal gaps).
#[derive(Clone, Debug)]
pub struct Toast {
    pub text: String,
    pub error: bool,
    pub until: Instant,
}

pub struct App {
    pub store: Arc<ConfigStore>,
    /// The resolved config, cached: `view` runs every frame.
    pub cfg: ShittyConfig,
    pub config_path: PathBuf,
    pub cli_keys: BTreeSet<String>,
    pub cli: Cli,
    pub shelf: Arc<Mutex<BookmarkShelf>>,
    pub probe: shitty_config::probe::BookmarkProbe,
    pub windows: BTreeMap<window::Id, TerminalWindow>,
    pub settings: Option<ui::settings::Window>,
    pub quick: QuickHandle,
    pub atlas: Arc<Mutex<GlyphAtlas>>,
    pub prefs: SystemPrefs,
    pub a11y: a11y::A11y,
    pub epoch: Instant,
    pub registry: PtyRegistry,
    pub config_rx: Rx<()>,
    pub scheme: &'static ColorScheme,
    pub chrome: Chrome,
    pub term_theme: TerminalTheme,
    pub remap: RemapTable,
    pub portal_status: Option<String>,
    pub toast: Option<Toast>,
    pub focused_window: Option<window::Id>,
    pub cursor: Point,
    pub drag: Option<DividerDrag>,
    pub ipc_server: Option<Arc<ipc::Server>>,
}

#[derive(Clone, Debug)]
pub struct DividerDrag {
    pub window: window::Id,
    pub path: Vec<usize>,
    pub direction: pane_tree::SplitDirection,
    pub origin: Point,
    pub area: Rectangle,
    pub start_near: f32,
}

#[derive(Clone)]
pub enum Message {
    Opened(window::Id),
    Closed(window::Id),
    Moved(window::Id, Point),
    Resized(window::Id, Size),
    Rescaled(window::Id, f32),
    CloseRequested(window::Id),
    Focused(window::Id),
    Unfocused(window::Id),
    IcedEvent(window::Id, Event),
    PaneEvent(PaneId, SessionEvent),
    Action(window::Id, Action),
    ConfigChanged,
    Blink,
    PeekTick,
    Clipboard(Option<String>),
    Sidebar(window::Id, ui::sidebar::Message),
    TabBar(window::Id, ui::tab_bar::Message),
    Palette(window::Id, ui::palette::Message),
    Snippets(window::Id, ui::snippets::Message),
    Settings(ui::settings::Message),
    Quick(ui::quick::Message),
    Ipc(ipc::Command),
    Prefs(SystemPrefs),
    A11y(a11y::Message),
    Toast(String, bool),
    Exit,
    Ignore,
}

impl App {
    pub fn config(&self) -> &ShittyConfig {
        &self.cfg
    }

    /// Re-read the store after a mutation and refresh everything derived.
    pub fn sync_config(&mut self) {
        self.cfg = self.store.config();
        self.refresh_theme();
    }

    pub fn window(&self, id: window::Id) -> Option<&TerminalWindow> {
        self.windows.get(&id)
    }

    pub fn window_mut(&mut self, id: window::Id) -> Option<&mut TerminalWindow> {
        self.windows.get_mut(&id)
    }

    pub fn window_of_pane(&self, pane: PaneId) -> Option<window::Id> {
        self.windows.iter().find(|(_, w)| w.panes.contains_key(&pane)).map(|(id, _)| *id)
    }

    pub fn toast(&mut self, text: impl Into<String>, error: bool) {
        self.toast =
            Some(Toast { text: text.into(), error, until: Instant::now() + Duration::from_secs(6) });
    }

    /// A shelf mutation returned false: name the file (the task's banner).
    pub fn shelf_failed(&mut self, ok: bool) {
        if !ok {
            let path = self.shelf.lock().unwrap().path.clone();
            self.toast(format!("{}: could not save bookmarks", path.display()), true);
        }
    }

    pub fn refresh_theme(&mut self) {
        self.scheme = schemes::find(&self.cfg.color_scheme)
            .or_else(|| schemes::find("default"))
            .expect("builtin default scheme");
        self.chrome = Chrome::from_config(&self.cfg, self.scheme, &self.prefs);
        let mut theme = TerminalTheme::from_config(&self.cfg, self.scheme);
        theme.reduce_transparency = self.prefs.reduce_transparency;
        self.term_theme = theme;
        let (rules, warnings) = RemapTable::parse(&self.cfg.remap);
        self.remap = rules;
        for warning in warnings {
            eprintln!("shitty: remap: {warning}");
        }
    }

    pub fn bookmarks_path(&self) -> PathBuf {
        self.shelf.lock().unwrap().path.clone()
    }

    pub fn reload_shelf(&mut self) {
        let items = {
            let mut shelf = self.shelf.lock().unwrap();
            shelf.reload();
            shelf.items.clone()
        };
        self.probe.watch(items);
    }
}

/// `~/` expansion for config-supplied paths.
pub fn shellexpand(path: &str) -> String {
    if let Some(rest) = path.strip_prefix("~/")
        && let Some(home) = std::env::var_os("HOME")
    {
        return PathBuf::from(home).join(rest).to_string_lossy().into_owned();
    }
    path.to_string()
}

pub fn boot(cli: Cli) -> (App, Task<Message>) {
    let mut store = match ConfigStore::load(&cli.config_path) {
        Ok(store) => store,
        Err(e) => {
            eprintln!("shitty: {}: {e}", cli.config_path.display());
            std::process::exit(1);
        }
    };
    let config_rx = match store.subscribe() {
        Ok(rx) => Rx::new(rx),
        Err(e) => {
            eprintln!("shitty: config watch unavailable: {e}");
            let (tx, rx) = mpsc::channel();
            drop(tx);
            Rx::new(rx)
        }
    };
    let cfg = store.config();
    let config_path = cli.config_path.clone();
    let store = Arc::new(store);
    let shelf_path = cfg
        .bookmarks_file
        .as_deref()
        .map(|p| PathBuf::from(shellexpand(p)))
        .or_else(|| shitty_config::bookmarks::default_bookmarks_path(&config_path))
        .unwrap_or_else(|| config_path.with_file_name("bookmarks.toml"));
    let shelf = BookmarkShelf::load(&shelf_path);
    let probe = shitty_config::probe::BookmarkProbe::new();
    probe.watch(shelf.items.clone());

    let scheme = schemes::find(&cfg.color_scheme)
        .or_else(|| schemes::find("default"))
        .expect("builtin default scheme");
    let prefs = SystemPrefs::default();
    let chrome = Chrome::from_config(&cfg, scheme, &prefs);
    let mut term_theme = TerminalTheme::from_config(&cfg, scheme);
    term_theme.reduce_transparency = prefs.reduce_transparency;
    let (remap, warnings) = RemapTable::parse(&cfg.remap);
    for warning in warnings {
        eprintln!("shitty: remap: {warning}");
    }

    let mut app = App {
        store,
        cfg,
        config_path,
        cli_keys: cli.cli_keys.clone(),
        cli,
        shelf: Arc::new(Mutex::new(shelf)),
        probe,
        windows: BTreeMap::new(),
        settings: None,
        quick: QuickHandle::default(),
        atlas: Arc::new(Mutex::new(GlyphAtlas::new())),
        prefs,
        a11y: a11y::A11y::new(),
        epoch: Instant::now(),
        registry: PtyRegistry::new(),
        config_rx,
        scheme,
        chrome,
        term_theme,
        remap,
        portal_status: None,
        toast: None,
        focused_window: None,
        cursor: Point::ORIGIN,
        drag: None,
        ipc_server: None,
    };

    let (id, task) = open_terminal_window(&mut app, None);
    app.focused_window = Some(id);

    let mut tasks = vec![task.map(Message::Opened)];
    match ipc::Server::bind() {
        Ok(server) => app.ipc_server = Some(Arc::new(server)),
        Err(e) => eprintln!("shitty: quick socket unavailable: {e}"),
    }
    if app.cfg.quick {
        ui::quick::spawn(&mut app, false);
    }
    tasks.push(portal::start(&mut app));
    tasks.push(a11y::activate(&mut app));
    (app, Task::batch(tasks))
}

/// Open a terminal window; `directory` overrides the config's.
pub fn open_terminal_window(
    app: &mut App,
    directory: Option<PathBuf>,
) -> (window::Id, Task<window::Id>) {
    let config = app.cfg.clone();
    let size = initial_size(&config);
    let settings = window::Settings {
        size,
        min_size: Some(Size::new(320.0, 200.0)),
        decorations: !config.no_decorations,
        transparent: config.background_opacity < 100,
        blur: config.background_blur != shitty_config::BackgroundBlur::Off,
        maximized: config.maximized,
        fullscreen: config.fullscreen,
        platform_specific: platform_specific(),
        ..window::Settings::default()
    };
    let (id, task) = window::open(settings);
    let font_size = config.fontsize;
    let fonts = Arc::new(Mutex::new(FontSystem::new(
        &config.font,
        &config.symbol_font,
        font_size as f32,
    )));
    let metrics = cell_metrics(&fonts, font_size);
    let mut state = TerminalWindow {
        tabs: Vec::new(),
        active: 0,
        font_size,
        fonts,
        metrics,
        inner_size: size,
        scale: 1.0,
        sidebar: ui::sidebar::State::default(),
        panes: BTreeMap::new(),
        pane_rects: BTreeMap::new(),
        dividers: Vec::new(),
        fullscreen: config.fullscreen,
        overlay: None,
        blink_on: true,
        focused: true,
        hover_link: None,
        position: Point::ORIGIN,
    };
    let dir = directory
        .or_else(|| app.cli.directory.clone())
        .or_else(|| config.directory.as_deref().map(|d| PathBuf::from(shellexpand(d))));
    let tab = new_tab(&app.registry, &config, &mut state, dir, None, None, String::new());
    state.tabs.push(tab);
    app.windows.insert(id, state);
    terminal::relayout(app, id);
    (id, task)
}

#[cfg(target_os = "linux")]
fn platform_specific() -> window::settings::PlatformSpecific {
    window::settings::PlatformSpecific { application_id: "shitty".into(), ..Default::default() }
}

#[cfg(not(target_os = "linux"))]
fn platform_specific() -> window::settings::PlatformSpecific {
    window::settings::PlatformSpecific::default()
}

/// `geometry` is `COLSxROWS`; the window is that grid, clamped to a minimum.
pub fn initial_size(config: &ShittyConfig) -> Size {
    let (cols, rows) = parse_geometry(&config.geometry).unwrap_or((80, 24));
    let fonts = Arc::new(Mutex::new(FontSystem::new(
        &config.font,
        &config.symbol_font,
        config.fontsize as f32,
    )));
    let metrics = cell_metrics(&fonts, config.fontsize);
    Size::new(
        (cols as f32 * metrics.width).max(320.0),
        (rows as f32 * metrics.height).max(200.0),
    )
}

pub fn parse_geometry(text: &str) -> Option<(u16, u16)> {
    let (c, r) = text.split_once(['x', 'X'])?;
    let cols: u16 = c.trim().parse().ok()?;
    let rows: u16 = r.trim().parse().ok()?;
    (cols > 0 && rows > 0).then_some((cols, rows))
}

/// Cell width is the advance of "0"; height is size × 1.2 (the plan's
/// deterministic Linux choice).
pub fn cell_metrics(fonts: &Arc<Mutex<FontSystem>>, font_size: u32) -> CellMetrics {
    let size_px = font_size as f32;
    let mut fonts = fonts.lock().unwrap();
    let width = fonts
        .face_for("0", false, false)
        .and_then(|face| fonts.rasterize("0", face, size_px))
        .map(|r| r.advance.ceil())
        .filter(|w| *w > 0.0)
        .unwrap_or((size_px * 0.6).ceil());
    CellMetrics { width, height: (size_px * 1.2).ceil() }
}

/// Spawn a pane and register its event receiver.
pub fn spawn_pane(
    registry: &PtyRegistry,
    config: &ShittyConfig,
    columns: u16,
    rows: u16,
    directory: Option<PathBuf>,
    program: Option<Vec<String>>,
) -> std::io::Result<Pane> {
    let id = next_id();
    let mut env = Vec::new();
    let shell = program
        .as_ref()
        .and_then(|p| p.first().cloned())
        .or_else(|| config.shell.clone())
        .or_else(|| std::env::var("SHELL").ok());
    if let Some(shell) = &shell
        && let Some(integration) = crate::shell_integration::install(
            &std::env::temp_dir(),
            config.shell_integration,
            shell,
            unsafe { libc::getuid() },
            std::env::var("ZDOTDIR").ok().as_deref(),
        )
    {
        env.extend(integration.env);
    }
    let explicit_shell = program.is_none() && config.shell.is_some();
    let program = match program {
        Some(words) => Some(words),
        None if explicit_shell => {
            let shell = config.shell.clone().unwrap();
            // PtySpawn applies the login argv0 only when it picks $SHELL
            // itself; an explicit shell gets -l instead.
            if config.login { Some(vec![shell, "-l".into()]) } else { Some(vec![shell]) }
        }
        None => None,
    };
    let session = Session::spawn(shitty_vt::PtySpawn {
        program,
        login: config.login,
        columns,
        rows,
        pixel_width: (columns as f32 * 8.0) as u16,
        pixel_height: (rows as f32 * 16.0) as u16,
        directory,
        env,
        version: VERSION.to_string(),
        save_lines: config.save_lines.min(u16::MAX as u32) as u16,
    })?;
    let snapshot = session.snapshot();
    registry.insert(id, session.subscribe());
    Ok(Pane {
        id,
        session,
        snapshot,
        input: shitty_term_gpu::InputState::default(),
        title: String::new(),
        exited: None,
        bell_until: None,
    })
}

/// Build a tab with one pane.
pub fn new_tab(
    registry: &PtyRegistry,
    config: &ShittyConfig,
    window: &mut TerminalWindow,
    directory: Option<PathBuf>,
    program: Option<Vec<String>>,
    title: Option<String>,
    folder: String,
) -> Tab {
    let (cols, rows) = grid_size(Rectangle::new(Point::ORIGIN, window.inner_size), window.metrics);
    let pane = match spawn_pane(registry, config, cols, rows, directory, program) {
        Ok(pane) => pane,
        Err(e) => {
            eprintln!("shitty: cannot start shell: {e}");
            std::process::exit(1);
        }
    };
    let id = pane.id;
    let mut tree = PaneTree::default();
    tree.root = Some(pane_tree::PaneNode::Leaf(id));
    window.panes.insert(id, pane);
    Tab { id: next_id(), title, tree, focused: id, bookmark: None, folder }
}

pub fn update(app: &mut App, message: Message) -> Task<Message> {
    match message {
        Message::Opened(id) => {
            if let Some(window) = app.windows.get_mut(&id) {
                window.focused = true;
            }
            app.focused_window = Some(id);
            terminal::relayout(app, id);
            a11y::refresh(app);
            Task::none()
        }
        Message::Closed(id) => {
            if let Some(window) = app.windows.remove(&id) {
                for pane in window.panes.values() {
                    app.registry.remove(pane.id);
                    pane.session.kill(libc::SIGHUP);
                }
            }
            if app.settings.as_ref().is_some_and(|s| s.id == id) {
                app.settings = None;
            }
            if app.focused_window == Some(id) {
                app.focused_window = app.windows.keys().next().copied();
            }
            if app.windows.is_empty() && app.settings.is_none() {
                return exit(app);
            }
            a11y::refresh(app);
            Task::none()
        }
        Message::Moved(id, position) => {
            if let Some(window) = app.windows.get_mut(&id) {
                window.position = position;
            }
            a11y::bounds(app, id);
            Task::none()
        }
        Message::Resized(id, size) => {
            if let Some(window) = app.windows.get_mut(&id) {
                window.inner_size = size;
            }
            terminal::relayout(app, id);
            a11y::bounds(app, id);
            Task::none()
        }
        Message::Rescaled(id, scale) => {
            if let Some(window) = app.windows.get_mut(&id) {
                window.scale = scale;
            }
            terminal::relayout(app, id);
            Task::none()
        }
        Message::CloseRequested(id) => {
            if app.settings.as_ref().is_some_and(|s| s.id == id) {
                return ui::settings::close_requested(app);
            }
            window::close(id)
        }
        Message::Focused(id) => {
            if let Some(window) = app.windows.get_mut(&id) {
                window.focused = true;
                if let Some(pane) = window.focused_pane() {
                    pane.session.with_core(|vt| vt.focus(true));
                }
            }
            app.focused_window = Some(id);
            a11y::focus(app, id, true);
            Task::none()
        }
        Message::Unfocused(id) => {
            if let Some(window) = app.windows.get_mut(&id) {
                window.focused = false;
                if let Some(pane) = window.focused_pane() {
                    pane.session.with_core(|vt| vt.focus(false));
                }
                window.overlay = None;
                ui::sidebar::cancel_transient(app, id);
            }
            app.drag = None;
            a11y::focus(app, id, false);
            Task::none()
        }
        Message::IcedEvent(id, event) => route_event(app, id, event),
        Message::PaneEvent(pane, event) => pane_event(app, pane, event),
        Message::Action(id, action) => perform(app, id, action),
        Message::ConfigChanged => {
            app.sync_config();
            for id in app.windows.keys().copied().collect::<Vec<_>>() {
                terminal::reconfigure(app, id);
            }
            if let Some(settings) = &app.settings {
                let id = settings.id;
                ui::settings::synchronize(app, id);
            }
            a11y::refresh(app);
            Task::none()
        }
        Message::Blink => {
            for window in app.windows.values_mut() {
                window.blink_on = !window.blink_on;
            }
            Task::none()
        }
        Message::PeekTick => {
            for id in app.windows.keys().copied().collect::<Vec<_>>() {
                ui::sidebar::tick(app, id);
            }
            if app.toast.as_ref().is_some_and(|t| Instant::now() >= t.until) {
                app.toast = None;
            }
            Task::none()
        }
        Message::Clipboard(Some(text)) => {
            if let Some(id) = app.focused_window
                && let Some(window) = app.windows.get_mut(&id)
                && let Some(pane) = window.focused_pane()
            {
                pane.session.with_core(|vt| vt.paste(text.as_bytes()));
            }
            Task::none()
        }
        Message::Clipboard(None) => Task::none(),
        Message::Sidebar(id, msg) => ui::sidebar::update(app, id, msg),
        Message::TabBar(id, msg) => ui::tab_bar::update(app, id, msg),
        Message::Palette(id, msg) => ui::palette::update(app, id, msg),
        Message::Snippets(id, msg) => ui::snippets::update(app, id, msg),
        Message::Settings(msg) => ui::settings::update(app, msg),
        Message::Quick(msg) => ui::quick::update(app, msg),
        Message::Ipc(command) => ui::quick::command(app, command),
        Message::Prefs(prefs) => {
            app.prefs = prefs;
            app.refresh_theme();
            for id in app.windows.keys().copied().collect::<Vec<_>>() {
                terminal::reconfigure(app, id);
            }
            Task::none()
        }
        Message::A11y(msg) => a11y::update(app, msg),
        Message::Toast(text, error) => {
            app.toast(text, error);
            Task::none()
        }
        Message::Exit => exit(app),
        Message::Ignore => Task::none(),
    }
}

fn exit(app: &mut App) -> Task<Message> {
    app.quick = QuickHandle::default(); // Drop kills the companion
    iced::exit()
}

/// Keyboard chords resolve to actions; everything else reaches the pane.
fn route_event(app: &mut App, id: window::Id, event: Event) -> Task<Message> {
    if app.settings.as_ref().is_some_and(|s| s.id == id) {
        return ui::settings::route_event(app, id, &event);
    }
    let has_overlay = app.windows.get(&id).is_some_and(|w| w.overlay.is_some());
    if let Event::Keyboard(iced::keyboard::Event::KeyPressed {
        key,
        modifiers,
        physical_key,
        ..
    }) = &event
    {
        let key = key
            .to_latin(*physical_key)
            .map(|c| iced::keyboard::Key::Character(c.to_string().into()))
            .unwrap_or_else(|| key.clone());
        let chord = Chord { modifiers: *modifiers, key };
        let chord = match app.remap.apply(&chord) {
            action::RemapResult::Unmapped => chord,
            action::RemapResult::Swallow => return Task::none(),
            action::RemapResult::Chord(mapped) => mapped,
        };
        let editable = app
            .windows
            .get(&id)
            .and_then(|w| w.focused_pane())
            .is_some_and(|p| p.session.with_core(|vt| vt.command_line_editable()));
        if let Some(action) = action::resolve(&chord, &app.cfg, editable) {
            return perform(app, id, action);
        }
    }
    if has_overlay {
        let palette = matches!(
            app.windows.get(&id).and_then(|w| w.overlay.as_ref()),
            Some(Overlay::Palette(_))
        );
        return if palette {
            ui::palette::route_event(app, id, &event)
        } else {
            ui::snippets::route_event(app, id, &event)
        };
    }
    terminal::route(app, id, &event)
}

fn pane_event(app: &mut App, pane_id: PaneId, event: SessionEvent) -> Task<Message> {
    let Some(id) = app.window_of_pane(pane_id) else { return Task::none() };
    let config = app.cfg.clone();
    let mut task = Task::none();
    let Some(window) = app.windows.get_mut(&id) else { return Task::none() };
    let Some(pane) = window.panes.get_mut(&pane_id) else { return Task::none() };
    match event {
        SessionEvent::Damaged => pane.snapshot = pane.session.snapshot(),
        SessionEvent::Title(title) => {
            pane.title = title;
            pane.snapshot = pane.session.snapshot();
        }
        SessionEvent::Bell => {
            pane.bell_until = Some(Instant::now() + Duration::from_millis(100));
        }
        SessionEvent::Exited { status } => {
            pane.exited = Some(status);
            pane.snapshot = pane.session.snapshot();
        }
        SessionEvent::ClipboardSet { clipboard, bytes } => {
            // OSC 52 sets are always honored; allowOsc52Read gates queries,
            // which the VT core answers itself.
            let text = String::from_utf8_lossy(&bytes).into_owned();
            task = if clipboard == 1 || config.osc52_select == shitty_config::Osc52Select::Primary {
                iced::clipboard::write_primary(text)
            } else {
                iced::clipboard::write(text)
            };
        }
        SessionEvent::OpenUri(uri) => {
            let allowed: Vec<String> = if config.uri_scheme.is_empty() {
                shitty_config::DEFAULT_URI_SCHEMES.iter().map(|s| (*s).to_string()).collect()
            } else {
                config.uri_scheme.clone()
            };
            let scheme = uri.split(':').next().unwrap_or("").to_ascii_lowercase();
            if allowed.iter().any(|s| s.eq_ignore_ascii_case(&scheme)) {
                let _ = std::process::Command::new("xdg-open").arg(&uri).spawn();
            }
        }
        SessionEvent::ResizeRequest { columns, rows } => {
            let metrics = window.metrics;
            let scale = window.scale;
            task = window::resize(
                id,
                Size::new(
                    columns as f32 * metrics.width * scale,
                    rows as f32 * metrics.height * scale,
                ),
            );
        }
    }
    task
}

/// Execute a resolved action against a window.
pub fn perform(app: &mut App, id: window::Id, action: Action) -> Task<Message> {
    let config = app.cfg.clone();
    let registry = app.registry.clone();
    match action {
        Action::Copy => {
            let Some(window) = app.windows.get(&id) else { return Task::none() };
            let Some(pane) = window.focused_pane() else { return Task::none() };
            match terminal::selected_text(&pane.snapshot) {
                Some(text) => iced::clipboard::write(text),
                // No selection: the chord belongs to the program.
                None => {
                    pane.session.write_input(&[0x03]);
                    Task::none()
                }
            }
        }
        Action::Paste => iced::clipboard::read().map(Message::Clipboard),
        Action::PastePrimary => iced::clipboard::read_primary().map(Message::Clipboard),
        Action::Clear => {
            if let Some(pane) = app.windows.get(&id).and_then(|w| w.focused_pane()) {
                pane.session.write_input(&[0x0c]);
            }
            Task::none()
        }
        Action::PageUp | Action::PageDown => {
            let up = action == Action::PageUp;
            let Some(window) = app.windows.get_mut(&id) else { return Task::none() };
            let Some(pane) = window.focused_pane_mut() else { return Task::none() };
            let rows = pane.snapshot.rows as i32;
            let alt_screen =
                pane.session.with_core(|vt| vt.modes() & shitty_vt::ffi::MODE_ALT_SCREEN != 0);
            if config.alt_scroll && alt_screen {
                let key = if up { shitty_vt::ffi::KEY_UP } else { shitty_vt::ffi::KEY_DOWN };
                for _ in 0..(rows / 2).max(1) {
                    pane.session.with_core(|vt| {
                        vt.key(&KeyEvent {
                            key,
                            action: 1,
                            modifiers: 0,
                            layout_codepoint: 0,
                            base_codepoint: 0,
                            shifted_codepoint: 0,
                        });
                    });
                }
            } else {
                let delta = if up { rows / 2 } else { -(rows / 2) };
                pane.session.with_core(|vt| vt.scroll(delta));
            }
            pane.snapshot = pane.session.snapshot();
            Task::none()
        }
        Action::IncFontSize | Action::DecFontSize | Action::ResetFontSize => {
            let Some(window) = app.windows.get_mut(&id) else { return Task::none() };
            let size = match action {
                Action::IncFontSize => (window.font_size + 1).min(255),
                Action::DecFontSize => window.font_size.saturating_sub(1).max(1),
                _ => config.fontsize,
            };
            if size != window.font_size {
                window.font_size = size;
                terminal::reconfigure(app, id);
            }
            Task::none()
        }
        Action::NewWindow => {
            let dir = app
                .windows
                .get(&id)
                .and_then(|w| w.focused_pane())
                .and_then(|p| p.session.foreground_pid())
                .and_then(process_cwd);
            let (new_id, task) = open_terminal_window(app, dir);
            app.focused_window = Some(new_id);
            task.map(Message::Opened)
        }
        Action::NewTab => {
            if !config.tabs {
                return Task::none();
            }
            let dir = app
                .windows
                .get(&id)
                .and_then(|w| w.focused_pane())
                .and_then(|p| p.session.foreground_pid())
                .and_then(process_cwd);
            let Some(window) = app.windows.get_mut(&id) else { return Task::none() };
            let tab = new_tab(&registry, &config, window, dir, None, None, String::new());
            window.tabs.push(tab);
            window.active = window.tabs.len() - 1;
            terminal::relayout(app, id);
            ui::sidebar::scroll_to_active(app, id);
            a11y::refresh(app);
            Task::none()
        }
        Action::CloseTab => close_focused(app, id),
        Action::SplitVertical | Action::SplitHorizontal => {
            if !config.panes {
                return Task::none();
            }
            let direction = if action == Action::SplitVertical {
                pane_tree::SplitDirection::Vertical
            } else {
                pane_tree::SplitDirection::Horizontal
            };
            let Some(window) = app.windows.get_mut(&id) else { return Task::none() };
            let focused = window.tab().focused;
            let dir = window
                .panes
                .get(&focused)
                .and_then(|p| p.session.foreground_pid())
                .and_then(process_cwd);
            let (cols, rows) =
                grid_size(Rectangle::new(Point::ORIGIN, window.inner_size), window.metrics);
            let Ok(pane) = spawn_pane(&registry, &config, cols, rows, dir, None) else {
                return Task::none();
            };
            let new_id = pane.id;
            window.panes.insert(new_id, pane);
            let tab = window.tab_mut();
            tab.tree.split(direction, focused, new_id);
            tab.focused = new_id;
            terminal::relayout(app, id);
            a11y::refresh(app);
            Task::none()
        }
        Action::FocusPaneLeft | Action::FocusPaneDown | Action::FocusPaneUp
        | Action::FocusPaneRight => {
            let side = match action {
                Action::FocusPaneLeft => pane_tree::Side::Left,
                Action::FocusPaneDown => pane_tree::Side::Down,
                Action::FocusPaneUp => pane_tree::Side::Up,
                _ => pane_tree::Side::Right,
            };
            let Some(window) = app.windows.get_mut(&id) else { return Task::none() };
            let tab = window.tab_mut();
            let next = tab.tree.focus_neighbour(tab.focused, side);
            if let Some(next) = next {
                tab.focused = next;
                if let Some(pane) = window.panes.get(&next) {
                    pane.session.with_core(|vt| vt.focus(true));
                }
            }
            Task::none()
        }
        Action::PrevTab | Action::NextTab => {
            if !config.tabs {
                return Task::none();
            }
            let Some(window) = app.windows.get_mut(&id) else { return Task::none() };
            let count = window.tabs.len();
            if count < 2 {
                return Task::none();
            }
            window.active = if action == Action::PrevTab {
                (window.active + count - 1) % count
            } else {
                (window.active + 1) % count
            };
            terminal::relayout(app, id);
            ui::sidebar::scroll_to_active(app, id);
            Task::none()
        }
        Action::SelectTab1 | Action::SelectTab2 | Action::SelectTab3 | Action::SelectTab4
        | Action::SelectTab5 | Action::SelectTab6 | Action::SelectTab7 | Action::SelectTab8
        | Action::SelectTab9 => {
            let n = match action {
                Action::SelectTab1 => 1,
                Action::SelectTab2 => 2,
                Action::SelectTab3 => 3,
                Action::SelectTab4 => 4,
                Action::SelectTab5 => 5,
                Action::SelectTab6 => 6,
                Action::SelectTab7 => 7,
                Action::SelectTab8 => 8,
                _ => 9,
            };
            let Some(window) = app.windows.get_mut(&id) else { return Task::none() };
            // 9 selects the last tab, as the C++ table does.
            let index = if n == 9 { window.tabs.len() - 1 } else { n - 1 };
            if index < window.tabs.len() {
                window.active = index;
                terminal::relayout(app, id);
                ui::sidebar::scroll_to_active(app, id);
            }
            Task::none()
        }
        Action::ToggleSidebar => {
            ui::sidebar::toggle(app, id);
            terminal::relayout(app, id);
            Task::none()
        }
        Action::CommandPalette => {
            if let Some(window) = app.windows.get_mut(&id) {
                window.overlay = Some(Overlay::Palette(ui::palette::State::default()));
            }
            ui::palette::opened(app, id);
            Task::none()
        }
        Action::QuickAccess => {
            if let Some(window) = app.windows.get_mut(&id) {
                window.overlay = Some(Overlay::Snippets(ui::snippets::State::default()));
            }
            Task::none()
        }
        Action::Settings => ui::settings::toggle(app),
        Action::Fullscreen => {
            let Some(window) = app.windows.get_mut(&id) else { return Task::none() };
            window.fullscreen = !window.fullscreen;
            let mode =
                if window.fullscreen { window::Mode::Fullscreen } else { window::Mode::Windowed };
            window::set_mode(id, mode)
        }
        Action::SelectCommandLine | Action::UndoCommandLine | Action::RedoCommandLine => {
            let Some(window) = app.windows.get_mut(&id) else { return Task::none() };
            let Some(pane) = window.focused_pane_mut() else { return Task::none() };
            pane.session.with_core(|vt| match action {
                Action::SelectCommandLine => vt.select_command_line(),
                Action::UndoCommandLine => vt.command_line_undo(false),
                _ => vt.command_line_undo(true),
            });
            pane.snapshot = pane.session.snapshot();
            Task::none()
        }
        Action::WordLeft | Action::WordRight | Action::LineStart | Action::LineEnd
        | Action::KillLine | Action::EraseWord => {
            if let Some(bytes) = action::editing_bytes(action)
                && let Some(pane) = app.windows.get(&id).and_then(|w| w.focused_pane())
            {
                pane.session.write_input(bytes);
            }
            Task::none()
        }
    }
}

/// Close the focused pane; the last pane closes the tab, the last tab
/// closes the window.
pub fn close_focused(app: &mut App, id: window::Id) -> Task<Message> {
    let replacement = {
        let Some(window) = app.windows.get_mut(&id) else { return Task::none() };
        let focused = window.tab().focused;
        let replacement = window.tab_mut().tree.close(focused);
        if let Some(pane) = window.panes.remove(&focused) {
            app.registry.remove(focused);
            pane.session.kill(libc::SIGHUP);
        }
        replacement
    };
    match replacement {
        Some(next) => {
            if let Some(window) = app.windows.get_mut(&id) {
                window.tab_mut().focused = next;
            }
            terminal::relayout(app, id);
            a11y::refresh(app);
            Task::none()
        }
        None => {
            let empty = {
                let Some(window) = app.windows.get_mut(&id) else { return Task::none() };
                window.tabs.remove(window.active);
                if window.tabs.is_empty() {
                    true
                } else {
                    window.active = window.active.min(window.tabs.len() - 1);
                    false
                }
            };
            if empty {
                return window::close(id);
            }
            terminal::relayout(app, id);
            ui::sidebar::scroll_to_active(app, id);
            a11y::refresh(app);
            Task::none()
        }
    }
}

pub fn view(app: &App, id: window::Id) -> Element<'_, Message> {
    if app.settings.as_ref().is_some_and(|s| s.id == id) {
        return ui::settings::view(app, id);
    }
    let Some(window) = app.windows.get(&id) else {
        return container(iced::widget::text("")).into();
    };
    let config = app.config();
    let content = terminal::view(app, id);
    let mut layers: Vec<Element<'_, Message>> = Vec::new();

    let layered = ui::sidebar::is_layered(app, id);
    let bar = ui::tab_bar::view(app, id);
    let sidebar = ui::sidebar::view(app, id);

    let mut main: Element<'_, Message> = content;
    let overlay_bar = if !config.auto_hide_chrome {
        if let Some(bar) = bar {
            main = column![bar, main].into();
        }
        None
    } else {
        bar
    };
    if !layered
        && let Some(sidebar) = sidebar
    {
        main = row![sidebar, main].into();
    }
    layers.push(main);
    if layered && let Some(panel) = ui::sidebar::panel(app, id) {
        layers.push(panel);
    }
    if let Some(bar) = overlay_bar {
        layers.push(bar);
    }
    if let Some(peek) = ui::sidebar::peek(app, id) {
        layers.push(peek);
    }
    match &window.overlay {
        Some(Overlay::Palette(_)) => layers.push(ui::palette::view(app, id)),
        Some(Overlay::Snippets(_)) => layers.push(ui::snippets::view(app, id)),
        None => {}
    }
    if let Some(menu) = ui::sidebar::menu(app, id) {
        layers.push(menu);
    }
    if let Some(dialog) = ui::sidebar::modal(app, id) {
        layers.push(dialog);
    }
    if let Some(toast) = &app.toast {
        layers.push(ui::modal::toast(toast));
    }
    let base = Stack::from_vec(layers).width(Length::Fill).height(Length::Fill);
    let alpha = app.term_theme.effective_bg_alpha();
    let bg = app.term_theme.default_bg;
    container(base)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(iced::Background::Color(iced::Color { a: alpha, ..bg })),
            ..Default::default()
        })
        .into()
}

pub fn title(app: &App, id: window::Id) -> String {
    if app.settings.as_ref().is_some_and(|s| s.id == id) {
        return "Settings".into();
    }
    app.windows
        .get(&id)
        .map(|w| w.display_title(app.config()))
        .unwrap_or_else(|| "Shitty".into())
}

pub fn theme(app: &App, _id: window::Id) -> Option<Theme> {
    Some(if app.prefs.dark { Theme::Dark } else { Theme::Light })
}

pub fn subscription(app: &App) -> Subscription<Message> {
    let mut subs = vec![
        window::events().map(|(id, event)| match event {
            window::Event::Opened { size, .. } => Message::Resized(id, size),
            window::Event::Closed => Message::Closed(id),
            window::Event::Moved(position) => Message::Moved(id, position),
            window::Event::Resized(size) => Message::Resized(id, size),
            window::Event::Rescaled(scale) => Message::Rescaled(id, scale),
            window::Event::CloseRequested => Message::CloseRequested(id),
            window::Event::Focused => Message::Focused(id),
            window::Event::Unfocused => Message::Unfocused(id),
            _ => Message::Ignore,
        }),
        iced::event::listen_with(|event, status, id| {
            // Chords must reach the app even when a text input has focus;
            // everything else a widget captured is already handled.
            if status == iced::event::Status::Captured && !matches!(event, Event::Keyboard(_)) {
                return None;
            }
            match event {
                Event::Keyboard(_) | Event::Mouse(_) | Event::InputMethod(_) | Event::Touch(_) => {
                    Some(Message::IcedEvent(id, event))
                }
                Event::Window(window::Event::FileDropped(_)) => Some(Message::IcedEvent(id, event)),
                _ => None,
            }
        }),
        Subscription::run_with(app.registry.clone(), |registry| {
            let registry = registry.clone();
            iced::stream::channel(64, async move |mut out| {
                loop {
                    for (pane, event) in registry.drain() {
                        let _ = out.try_send(Message::PaneEvent(pane, event));
                    }
                    tokio::time::sleep(Duration::from_millis(8)).await;
                }
            })
        }),
        Subscription::run_with(app.config_rx.clone(), |rx| {
            let rx = rx.clone();
            iced::stream::channel(8, async move |mut out| {
                loop {
                    for () in rx.drain() {
                        let _ = out.try_send(Message::ConfigChanged);
                    }
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            })
        }),
        iced::time::every(Duration::from_millis(500)).map(|_| Message::Blink),
        iced::time::every(Duration::from_millis(300)).map(|_| Message::PeekTick),
    ];
    if let Some(server) = &app.ipc_server {
        subs.push(ipc::subscription(server.clone()).map(Message::Ipc));
    }
    subs.push(portal::subscription(app));
    subs.push(a11y::subscription(app));
    subs.push(ui::quick::subscription(app));
    Subscription::batch(subs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geometry_parses_and_rejects_degenerate() {
        assert_eq!(parse_geometry("100x30"), Some((100, 30)));
        assert_eq!(parse_geometry(" 80 X 24 "), Some((80, 24)));
        assert_eq!(parse_geometry("0x24"), None);
        assert_eq!(parse_geometry("80x0"), None);
        assert_eq!(parse_geometry("80"), None);
        assert_eq!(parse_geometry("axb"), None);
    }

    #[test]
    fn initial_size_follows_geometry_and_clamps() {
        let mut config = ShittyConfig::default();
        config.fontsize = 14;
        config.geometry = "100x30".into();
        let big = initial_size(&config);
        config.geometry = "2x2".into();
        let small = initial_size(&config);
        // Premise: the two geometries really differ before asserting the clamp.
        assert_ne!(big, small);
        assert!(big.width > 320.0 && big.height > 200.0);
        assert_eq!(small, Size::new(320.0, 200.0));
    }

    #[test]
    fn cell_metrics_are_positive_and_scale_with_size() {
        let config = ShittyConfig::default();
        let small = Arc::new(Mutex::new(FontSystem::new(&config.font, &config.symbol_font, 10.0)));
        let large = Arc::new(Mutex::new(FontSystem::new(&config.font, &config.symbol_font, 20.0)));
        let a = cell_metrics(&small, 10);
        let b = cell_metrics(&large, 20);
        assert!(a.width > 0.0 && a.height > 0.0);
        assert!(b.width > a.width && b.height > a.height);
        assert_eq!(a.height, 12.0);
        assert_eq!(b.height, 24.0);
    }

    #[test]
    fn shellexpand_only_touches_leading_tilde_slash() {
        // SAFETY: a name no other test reads.
        unsafe { std::env::set_var("SHITTY_APP_TEST_HOME", "/tmp/home") };
        let home = std::env::var("SHITTY_APP_TEST_HOME").unwrap();
        assert_eq!(shellexpand("~/x"), format!("{home}/x").replace("/tmp/home", &std::env::var("HOME").unwrap_or_else(|_| "/tmp/home".into())));
        assert_eq!(shellexpand("/abs/x"), "/abs/x");
        assert_eq!(shellexpand("~user/x"), "~user/x");
        assert_eq!(shellexpand("rel/x"), "rel/x");
    }
}
