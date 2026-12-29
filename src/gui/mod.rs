//! Interface graphique : une boîte de dialogue Win32 sans modèle externe.

mod draw;
mod explorer;
mod worker;

use crate::core::copy::{Action, Layout, Progress, Report, failures_text, report_text};
use crate::core::date::Day;
use crate::core::device::{COPIED, DCIM, MediaFile};
use crate::core::selection::{Check, DateTree, Kind};
use crate::i18n::Tr;
use draw::{History, Picture};
use std::cell::{Cell, OnceCell, RefCell};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Instant;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, GetFocus, VK_SPACE};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};
use worker::{Command, Event, Shared, Source, Stage};

/// Taille de la zone client, en pixels à 96 ppp comme toutes les positions.
const SIZE: (i32, i32) = (780, 560);
const WM_WORKER: u32 = WM_APP + 1;
const TIMER: usize = 1;
const TIMER_MS: u32 = 500;

// Styles des contrôles STATIC (winuser.h).
const SS_CENTER: u32 = 0x1;
const SS_OWNERDRAW: u32 = 0xD;
const SS_NOPREFIX: u32 = 0x80;

const NEXT: i32 = 1; // IDOK : bouton par défaut
const ESCAPE: i32 = 2; // IDCANCEL : Échap et croix de fermeture
const INTRO: i32 = 100;
const STEPS: i32 = 101;
const PICTURE: i32 = 102;
const STATUS: i32 = 103;
const DEST_LABEL: i32 = 110;
const DEST: i32 = 111;
const BROWSE: i32 = 112;
const ADVANCED: i32 = 113;
const ACTION_GROUP: i32 = 114;
const ACTION_DELETE: i32 = 115;
const ACTION_KEEP: i32 = 116;
const ACTION_MOVE: i32 = 117;
const SOURCE_LABEL: i32 = 118;
const SOURCE: i32 = 119;
const LAYOUT_LABEL: i32 = 120;
const LAYOUT: i32 = 121;
const SOURCE_BROWSE: i32 = 122;
const FILTER_HINT: i32 = 130;
const TREE: i32 = 131;
const SUMMARY: i32 = 132;
const PROGRESS: i32 = 140;
const REMAINING: i32 = 141;
const TOTAL: i32 = 142;
const SPEED: i32 = 143;
const GRAPH_LABEL: i32 = 144;
const GRAPH: i32 = 145;
const RESULT: i32 = 146;
const BACK: i32 = 150;

const ACTIONS: [(i32, &str, Action); 3] = [
    (ACTION_DELETE, "action_delete", Action::Delete),
    (ACTION_KEEP, "action_keep", Action::Keep),
    (ACTION_MOVE, "action_move", Action::MoveToCopied),
];
const LAYOUTS: [(&str, Layout); 3] = [
    ("layout_flat", Layout::Flat),
    ("layout_year", Layout::Year),
    ("layout_month", Layout::YearMonth),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Help,
    Options,
    Photos,
    Copy,
}

/// Condition d'affichage d'un contrôle.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Show {
    Always,
    On(Page),
    Advanced,
}

struct Control {
    id: i32,
    class: PCWSTR,
    style: u32,
    border: bool,
    show: Show,
    rect: [i32; 4],
    /// Clé de traduction, ou texte littéral si aucune clé ne correspond.
    text: &'static str,
}

fn controls() -> Vec<Control> {
    use Page::*;
    use Show::*;
    let mut list = Vec::new();
    let mut add = |id, class, style, border, show, rect, text| {
        list.push(Control { id, class, style, border, show, rect, text });
    };
    let (label, button, edit, combo) = (w!("STATIC"), w!("BUTTON"), w!("EDIT"), w!("COMBOBOX"));
    let tab = WS_TABSTOP.0;
    let owner = SS_OWNERDRAW;
    let radio = BS_AUTORADIOBUTTON as u32;
    let drop = CBS_DROPDOWNLIST as u32 | WS_VSCROLL.0 | tab;
    let tree = TVS_HASBUTTONS | TVS_HASLINES | TVS_LINESATROOT | TVS_SHOWSELALWAYS | tab;

    add(INTRO, label, SS_NOPREFIX, false, Always, [16, 12, 748, 20], "intro");
    add(STEPS, label, owner, false, Always, [16, 42, 748, 72], "");

    add(PICTURE, label, owner, false, On(Help), [16, 122, 748, 330], "");
    add(STATUS, label, SS_CENTER | SS_NOPREFIX, false, On(Help), [16, 464, 748, 40], "");

    add(DEST_LABEL, label, 0, false, On(Options), [16, 128, 748, 20], "dest_label");
    add(DEST, edit, tab | ES_AUTOHSCROLL as u32, true, On(Options), [16, 150, 700, 24], "");
    add(BROWSE, button, tab, false, On(Options), [724, 149, 40, 26], "...");
    add(ADVANCED, button, tab, false, On(Options), [16, 188, 200, 28], "advanced_show");
    add(SOURCE_LABEL, label, 0, false, Advanced, [16, 235, 240, 20], "source_label");
    let read_only = tab | (ES_AUTOHSCROLL | ES_READONLY) as u32;
    add(SOURCE, edit, read_only, true, Advanced, [264, 231, 452, 24], "");
    add(SOURCE_BROWSE, button, tab, false, Advanced, [724, 230, 40, 26], "...");
    add(LAYOUT_LABEL, label, 0, false, Advanced, [16, 272, 240, 20], "layout_label");
    add(LAYOUT, combo, drop, false, Advanced, [264, 268, 500, 200], "");
    add(ACTION_GROUP, button, BS_GROUPBOX as u32, false, Advanced, [16, 308, 748, 112], "action_title");
    for (i, (id, text, _)) in ACTIONS.into_iter().enumerate() {
        let first = if i == 0 { WS_GROUP.0 | tab } else { 0 };
        let y = 332 + 27 * i as i32;
        add(id, button, radio | first, false, Advanced, [32, y, 700, 22], text);
    }

    // WS_GROUP termine le groupe des boutons radio.
    add(FILTER_HINT, label, SS_NOPREFIX | WS_GROUP.0, false, On(Photos), [16, 122, 748, 20], "");
    add(TREE, WC_TREEVIEWW, tree, true, On(Photos), [16, 146, 748, 312], "");
    add(SUMMARY, label, SS_NOPREFIX, false, On(Photos), [16, 466, 460, 40], "");

    add(PROGRESS, PROGRESS_CLASSW, 0, false, On(Copy), [16, 126, 748, 22], "");
    add(REMAINING, label, 0, false, On(Copy), [16, 160, 240, 20], "");
    add(TOTAL, label, 0, false, On(Copy), [270, 160, 240, 20], "");
    add(SPEED, label, 0, false, On(Copy), [524, 160, 240, 20], "");
    add(GRAPH_LABEL, label, 0, false, On(Copy), [16, 192, 748, 20], "copy_graph");
    add(GRAPH, label, owner, false, On(Copy), [16, 214, 748, 238], "");
    add(RESULT, label, SS_NOPREFIX, false, On(Copy), [16, 460, 748, 40], "copy_running");

    add(BACK, button, tab, false, On(Photos), [500, 514, 128, 30], "back");
    add(NEXT, button, tab | BS_DEFPUSHBUTTON as u32, false, Always, [636, 514, 128, 30], "next");
    list
}

enum Scan {
    Running(usize),
    Done,
    Failed(String),
}

struct State {
    page: Page,
    stage: Stage,
    advanced: bool,
    /// Identifiant du smartphone auquel se rapportent les champs suivants.
    phone: String,
    source: Source,
    source_label: String,
    /// Jours décochés avant une coupure de la connexion.
    excluded: Vec<Day>,
    scan: Scan,
    files: Vec<MediaFile>,
    tree: DateTree,
    items: Vec<HTREEITEM>,
    progress: Progress,
    history: History,
    started: Instant,
    sampled: (Instant, u64),
    recent: Vec<f64>,
    elapsed: u64,
    /// Copie terminée : le bouton ferme la fenêtre.
    finished: bool,
    /// Copie menée à son terme, sans annulation ni interruption.
    complete: bool,
    /// Fermeture demandée pendant la copie.
    closing: bool,
}

struct App {
    hwnd: HWND,
    tr: Tr,
    controls: Vec<Control>,
    pictures: [Picture; 3],
    commands: Sender<Command>,
    events: Receiver<Event>,
    shared: Arc<Shared>,
    state: RefCell<State>,
    dpi: Cell<u32>,
    font: Cell<HFONT>,
    bold: Cell<HFONT>,
    checks: Cell<HIMAGELIST>,
}

thread_local! {
    static APP: OnceCell<App> = const { OnceCell::new() };
    static TR: Cell<Option<Tr>> = const { Cell::new(None) };
}

/// Affiche la fenêtre et rend la main à sa fermeture.
pub fn run(tr: Tr) {
    #[repr(C, align(4))]
    struct Template(DLGTEMPLATE, [u16; 3]); // sans menu, classe standard, sans titre

    TR.set(Some(tr));
    draw::init();
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let classes = INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_TREEVIEW_CLASSES | ICC_PROGRESS_CLASS | ICC_STANDARD_CLASSES,
        };
        let _ = InitCommonControlsEx(&classes);
        let style = WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let template = Template(
            DLGTEMPLATE {
                style: style.0 | DS_CENTER as u32,
                dwExtendedStyle: WS_EX_APPWINDOW.0,
                ..Default::default()
            },
            [0; 3],
        );
        let module = GetModuleHandleW(None).unwrap_or_default();
        DialogBoxIndirectParamW(
            Some(module.into()),
            (&raw const template).cast(),
            None,
            Some(dialog_proc),
            LPARAM(0),
        );
    }
}

unsafe extern "system" fn dialog_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    APP.with(|cell| {
        if msg == WM_INITDIALOG {
            let app = cell.get_or_init(|| App::new(hwnd, TR.take().expect("traductions")));
            app.init();
            return 1;
        }
        cell.get().map_or(0, |app| app.message(msg, wp, lp))
    })
}

impl App {
    fn new(hwnd: HWND, tr: Tr) -> Self {
        let (commands, command_rx) = channel();
        let (event_tx, events) = channel();
        let shared = Arc::new(Shared::default());
        explorer::watch(shared.clone());
        let window = hwnd.0 as isize;
        worker::spawn(command_rx, shared.clone(), move |event| {
            if event_tx.send(event).is_ok() {
                let hwnd = HWND(window as _);
                let _ = unsafe { PostMessageW(Some(hwnd), WM_WORKER, WPARAM(0), LPARAM(0)) };
            }
        });
        let now = Instant::now();
        Self {
            hwnd,
            tr,
            controls: controls(),
            pictures: [
                Picture::load(include_bytes!("../../assets/aide_connect_usb.png")),
                Picture::load(include_bytes!("../../assets/aide_access_fichier.png")),
                Picture::load(include_bytes!("../../assets/aide_access_DCIM.png")),
            ],
            commands,
            events,
            shared,
            state: RefCell::new(State {
                page: Page::Help,
                stage: Stage::Phone,
                advanced: false,
                phone: String::new(),
                source: None,
                source_label: String::new(),
                excluded: Vec::new(),
                scan: Scan::Running(0),
                files: Vec::new(),
                tree: DateTree::default(),
                items: Vec::new(),
                progress: Progress::default(),
                history: History::new(),
                started: now,
                sampled: (now, 0),
                recent: Vec::new(),
                elapsed: 0,
                finished: false,
                complete: false,
                closing: false,
            }),
            dpi: Cell::new(96),
            font: Cell::default(),
            bold: Cell::default(),
            checks: Cell::default(),
        }
    }

    // --- Accès aux contrôles ---------------------------------------------

    fn item(&self, id: i32) -> HWND {
        unsafe { GetDlgItem(Some(self.hwnd), id) }.unwrap_or_default()
    }

    fn send(&self, id: i32, msg: u32, wp: usize, lp: isize) -> isize {
        unsafe { SendMessageW(self.item(id), msg, Some(WPARAM(wp)), Some(LPARAM(lp))).0 }
    }

    fn set_text(&self, id: i32, text: &str) {
        let _ = unsafe { SetWindowTextW(self.item(id), &HSTRING::from(text)) };
    }

    fn text(&self, id: i32) -> String {
        unsafe {
            let hwnd = self.item(id);
            let mut buf = vec![0u16; GetWindowTextLengthW(hwnd) as usize + 1];
            let len = GetWindowTextW(hwnd, &mut buf) as usize;
            String::from_utf16_lossy(&buf[..len])
        }
    }

    fn enable(&self, id: i32, enabled: bool) {
        let _ = unsafe { EnableWindow(self.item(id), enabled) };
    }

    fn redraw(&self, id: i32) {
        let _ = unsafe { InvalidateRect(Some(self.item(id)), None, false) };
    }

    fn combo_add(&self, id: i32, text: &str) {
        self.send(id, CB_ADDSTRING, 0, HSTRING::from(text).as_ptr() as isize);
    }

    fn message_box(&self, text: &str, style: MESSAGEBOX_STYLE) -> MESSAGEBOX_RESULT {
        unsafe { MessageBoxW(Some(self.hwnd), &HSTRING::from(text), w!("DCIMcopy"), style) }
    }

    // --- Création et disposition -----------------------------------------

    fn init(&self) {
        unsafe {
            let _ = SetWindowTextW(self.hwnd, w!("DCIMcopy"));
            // Le redimensionnement selon l'écran est géré par `layout`.
            let _ = SetDialogDpiChangeBehavior(self.hwnd, DDC_DISABLE_ALL, DDC_DISABLE_ALL);
            let module: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
            for (kind, metric) in [(ICON_BIG, SM_CXICON), (ICON_SMALL, SM_CXSMICON)] {
                let size = GetSystemMetrics(metric);
                let name = PCWSTR(1 as _);
                if let Ok(icon) = LoadImageW(Some(module), name, IMAGE_ICON, size, size, LR_DEFAULTCOLOR) {
                    SendMessageW(self.hwnd, WM_SETICON, Some(WPARAM(kind as usize)), Some(LPARAM(icon.0 as isize)));
                }
            }
            for c in &self.controls {
                let ex = if c.border { WS_EX_CLIENTEDGE } else { WINDOW_EX_STYLE(0) };
                let _ = CreateWindowExW(
                    ex,
                    c.class,
                    &HSTRING::from(self.tr.get(c.text)),
                    WS_CHILD | WINDOW_STYLE(c.style),
                    0, 0, 0, 0,
                    Some(self.hwnd),
                    Some(HMENU(c.id as _)),
                    Some(module),
                    None,
                );
            }
            let _ = SetWindowTheme(self.item(TREE), w!("Explorer"), None);
        }
        self.send(ACTION_DELETE, BM_SETCHECK, 1, 0);
        for (key, _) in LAYOUTS {
            self.combo_add(LAYOUT, self.tr.get(key));
        }
        self.send(LAYOUT, CB_SETCURSEL, 0, 0);
        self.layout(unsafe { GetDpiForWindow(self.hwnd) }, None);
        self.show(Page::Help);
    }

    /// Dimensionne la fenêtre et ses contrôles pour la résolution donnée.
    fn layout(&self, dpi: u32, position: Option<POINT>) {
        let px = |v: i32| v * dpi as i32 / 96;
        self.dpi.set(dpi);
        unsafe {
            let mut metrics = NONCLIENTMETRICSW {
                cbSize: size_of::<NONCLIENTMETRICSW>() as u32,
                ..Default::default()
            };
            let size = metrics.cbSize;
            let _ = SystemParametersInfoForDpi(
                SPI_GETNONCLIENTMETRICS.0, size, Some((&raw mut metrics).cast()), 0, dpi,
            );
            let mut logfont = metrics.lfMessageFont;
            let regular = CreateFontIndirectW(&logfont);
            logfont.lfWeight = 700;
            let bold = CreateFontIndirectW(&logfont);
            for c in &self.controls {
                let hwnd = self.item(c.id);
                let font = if matches!(c.id, NEXT | BACK) { bold } else { regular };
                SendMessageW(hwnd, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
                let [x, y, w, h] = c.rect.map(px);
                let _ = MoveWindow(hwnd, x, y, w, h, true);
            }
            let _ = DeleteObject(self.font.replace(regular).into());
            let _ = DeleteObject(self.bold.replace(bold).into());

            let checks = draw::check_images(self.item(TREE), dpi);
            self.send(TREE, TVM_SETIMAGELIST, TVSIL_STATE as usize, checks.0);
            let _ = ImageList_Destroy(Some(self.checks.replace(checks)));

            let mut rect = RECT { left: 0, top: 0, right: px(SIZE.0), bottom: px(SIZE.1) };
            let style = WINDOW_STYLE(GetWindowLongW(self.hwnd, GWL_STYLE) as u32);
            let ex = WINDOW_EX_STYLE(GetWindowLongW(self.hwnd, GWL_EXSTYLE) as u32);
            let _ = AdjustWindowRectExForDpi(&mut rect, style, false, ex, dpi);
            let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
            let at = position.unwrap_or_else(|| {
                let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
                let monitor = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
                let _ = GetMonitorInfoW(monitor, &mut info);
                let r = info.rcWork;
                POINT {
                    x: r.left.max((r.left + r.right - w) / 2),
                    y: r.top.max((r.top + r.bottom - h) / 2),
                }
            });
            let _ = SetWindowPos(self.hwnd, None, at.x, at.y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
            let _ = InvalidateRect(Some(self.hwnd), None, true);
        }
    }

    /// Affiche un écran et place le focus sur son contrôle principal.
    fn show(&self, page: Page) {
        let advanced = {
            let mut st = self.state.borrow_mut();
            st.page = page;
            st.advanced
        };
        for c in &self.controls {
            let visible = match c.show {
                Show::Always => c.id != NEXT || page != Page::Help,
                Show::On(p) => p == page,
                Show::Advanced => page == Page::Options && advanced,
            };
            let _ = unsafe { ShowWindow(self.item(c.id), if visible { SW_SHOWNA } else { SW_HIDE }) };
        }
        self.set_text(ADVANCED, self.tr.get(if advanced { "advanced_hide" } else { "advanced_show" }));
        self.set_text(NEXT, self.tr.get(if page == Page::Copy { "cancel" } else { "next" }));
        match page {
            Page::Help => self.show_stage(),
            Page::Options => self.update_next(),
            Page::Photos => self.update_photos(),
            Page::Copy => self.enable(NEXT, true),
        }
        let focus = match page {
            Page::Help => None,
            Page::Options => Some(DEST),
            Page::Photos => Some(TREE),
            Page::Copy => Some(NEXT),
        };
        if let Some(id) = focus {
            let target = WPARAM(self.item(id).0 as usize);
            unsafe { SendMessageW(self.hwnd, WM_NEXTDLGCTL, Some(target), Some(LPARAM(1))) };
        }
        self.redraw(STEPS);
    }

    fn show_stage(&self) {
        let key = match self.state.borrow().stage {
            Stage::Phone => "status_phone",
            Stage::Storage => "status_storage",
            Stage::Dcim => "status_dcim",
        };
        self.set_text(STATUS, self.tr.get(key));
        self.redraw(PICTURE);
        self.redraw(STEPS);
    }

    fn update_next(&self) {
        self.enable(NEXT, !self.text(DEST).trim().is_empty());
    }

    // --- Messages ---------------------------------------------------------

    fn message(&self, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
        match msg {
            WM_COMMAND => self.command((wp.0 & 0xFFFF) as i32, (wp.0 >> 16) as u32),
            WM_NOTIFY => return self.notify(lp),
            WM_DRAWITEM => self.draw(unsafe { &*(lp.0 as *const DRAWITEMSTRUCT) }),
            WM_TIMER => self.sample(),
            WM_WORKER => {
                while let Ok(event) = self.events.try_recv() {
                    self.event(event);
                }
            }
            WM_DPICHANGED => {
                let rect = unsafe { &*(lp.0 as *const RECT) };
                self.layout((wp.0 & 0xFFFF) as u32, Some(POINT { x: rect.left, y: rect.top }));
            }
            _ => return 0,
        }
        1
    }

    fn command(&self, id: i32, code: u32) {
        let page = self.state.borrow().page;
        match id {
            NEXT => match page {
                Page::Help => {}
                Page::Options => self.accept_options(),
                // Entrée dans l'arbre ne doit pas lancer la copie par mégarde.
                Page::Photos if unsafe { GetFocus() } == self.item(NEXT) => self.start_copy(),
                Page::Photos => {}
                Page::Copy => self.stop_or_close(false),
            },
            ESCAPE => self.stop_or_close(true),
            BACK => self.show(Page::Options),
            BROWSE => {
                if let Some(path) = self.pick_folder() {
                    self.set_text(DEST, &path);
                }
            }
            DEST if code == EN_CHANGE && page == Page::Options => self.update_next(),
            ADVANCED => {
                let mut st = self.state.borrow_mut();
                st.advanced = !st.advanced;
                drop(st);
                self.show(Page::Options);
            }
            SOURCE_BROWSE => self.choose_source(),
            // Le nom de la dernière étape dépend de l'action.
            ACTION_DELETE | ACTION_KEEP | ACTION_MOVE if code == BN_CLICKED => self.redraw(STEPS),
            _ => {}
        }
    }

    fn event(&self, event: Event) {
        let page = self.state.borrow().page;
        match event {
            // L'écran de copie garde son bilan même si le smartphone est débranché.
            Event::Waiting(stage) if page != Page::Copy => {
                let changed = std::mem::replace(&mut self.state.borrow_mut().stage, stage) != stage;
                if page != Page::Help {
                    self.show(Page::Help);
                } else if changed {
                    self.show_stage();
                }
            }
            Event::Ready { phone, source } if page != Page::Copy => {
                let same = {
                    let mut st = self.state.borrow_mut();
                    let same = st.phone == phone;
                    if !same {
                        st.phone = phone;
                        st.source = None;
                        st.excluded.clear();
                    }
                    if st.source.is_none() {
                        st.source_label = source;
                    }
                    same
                };
                self.start_scan();
                // Après une brève coupure, l'écran affiché est conservé. Avec un
                // autre smartphone, la sélection est à refaire.
                if page == Page::Help || (page == Page::Photos && !same) {
                    self.show(Page::Options);
                }
            }
            Event::Lost if page != Page::Copy => {
                {
                    let mut st = self.state.borrow_mut();
                    if !st.tree.nodes.is_empty() {
                        st.excluded = st.tree.unselected();
                    }
                }
                self.reset_scan();
            }
            Event::Scanning { generation, count } if self.is_current(generation) => {
                self.state.borrow_mut().scan = Scan::Running(count);
                if page == Page::Photos {
                    self.update_photos();
                }
            }
            Event::Scanned { generation, result } if self.is_current(generation) => {
                let result = result.map_err(|e| e.text(&self.tr));
                {
                    let mut st = self.state.borrow_mut();
                    match result {
                        Ok(files) => {
                            let mut tree = DateTree::new(&files);
                            tree.exclude(&st.excluded);
                            st.tree = tree;
                            st.files = files;
                            st.scan = Scan::Done;
                        }
                        Err(e) => st.scan = Scan::Failed(e),
                    }
                }
                self.fill_tree();
                if page == Page::Photos {
                    self.update_photos();
                }
            }
            Event::Progress(progress) => {
                self.state.borrow_mut().progress = progress;
                self.show_progress();
            }
            Event::Done(report) => self.finish(&report),
            _ => {}
        }
    }

    fn is_current(&self, generation: u64) -> bool {
        self.shared.generation.load(Ordering::Relaxed) == generation
    }

    // --- Destination et options -------------------------------------------

    fn pick_folder(&self) -> Option<String> {
        unsafe {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
            dialog.SetOptions(FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST).ok()?;
            dialog.SetTitle(&HSTRING::from(self.tr.get("dest_pick"))).ok()?;
            dialog.Show(Some(self.hwnd)).ok()?;
            let path = dialog.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
            let text = path.to_string().ok();
            CoTaskMemFree(Some(path.0 as _));
            text
        }
    }

    /// Choisit le dossier source dans le smartphone avec le sélecteur de Windows.
    fn choose_source(&self) {
        let phone = self.state.borrow().phone.clone();
        let Some(path) = self.pick_source(&phone) else { return };
        // Le smartphone a pu changer pendant que le sélecteur était ouvert.
        let current = self.state.borrow().phone == phone;
        let copied = matches!(&path[..], [.., parent, name]
            if parent.eq_ignore_ascii_case(DCIM) && name.eq_ignore_ascii_case(COPIED));
        if path.is_empty() || copied || !current {
            self.message_box(self.tr.get("source_error"), MB_ICONWARNING);
            return;
        }
        {
            let mut st = self.state.borrow_mut();
            st.source_label = path.join("\\");
            st.source = Some(path);
            st.excluded.clear();
        }
        self.start_scan();
    }

    /// Noms des dossiers depuis le stockage ; vide si le dossier choisi n'est
    /// pas dans le smartphone, `None` si le choix est annulé.
    fn pick_source(&self, phone: &str) -> Option<Vec<String>> {
        let name = |item: &IShellItem, kind: SIGDN| {
            unsafe { item.GetDisplayName(kind) }.map(crate::core::device::take).unwrap_or_default()
        };
        let phone = phone.to_lowercase();
        unsafe {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
            // Sans FOS_FORCEFILESYSTEM : un smartphone n'a pas de lettre de lecteur.
            dialog.SetOptions(FOS_PICKFOLDERS | FOS_PATHMUSTEXIST | FOS_NOCHANGEDIR).ok()?;
            dialog.SetTitle(&HSTRING::from(self.tr.get("source_pick"))).ok()?;
            // S'ouvre directement sur le smartphone, situé dans « Ce PC ».
            let root = format!("::{{20D04FE0-3AEA-1069-A2D8-08002B30309D}}\\{phone}");
            let root: windows::core::Result<IShellItem> =
                SHCreateItemFromParsingName(&HSTRING::from(root), None);
            if let Ok(root) = root {
                let _ = dialog.SetFolder(&root);
            }
            dialog.Show(Some(self.hwnd)).ok()?;

            let mut item = dialog.GetResult().ok()?;
            let mut path = Vec::new();
            while !name(&item, SIGDN_DESKTOPABSOLUTEPARSING).to_lowercase().ends_with(&phone) {
                path.push(name(&item, SIGDN_NORMALDISPLAY));
                match item.GetParent() {
                    Ok(parent) => item = parent,
                    Err(_) => return Some(Vec::new()), // hors du smartphone
                }
            }
            path.reverse();
            Some(path)
        }
    }

    fn destination(&self) -> PathBuf {
        PathBuf::from(self.text(DEST).trim())
    }

    fn accept_options(&self) {
        let path = self.destination();
        if !path.is_absolute() {
            self.message_box(self.tr.get("dest_absolute"), MB_ICONWARNING);
        } else if let Err(e) = std::fs::create_dir_all(&path) {
            let text = self.tr.fmt("dest_error", &[("error", &e.to_string())]);
            self.message_box(&text, MB_ICONWARNING);
        } else {
            self.show(Page::Photos);
        }
    }

    fn action(&self) -> (&'static str, Action) {
        ACTIONS
            .into_iter()
            .find(|(id, ..)| self.send(*id, BM_GETCHECK, 0, 0) == 1)
            .map_or((ACTIONS[0].1, ACTIONS[0].2), |(_, key, action)| (key, action))
    }

    // --- Choix des photos ---------------------------------------------------

    fn start_scan(&self) {
        let generation = self.reset_scan();
        let (source, label) = {
            let st = self.state.borrow();
            (st.source.clone(), st.source_label.clone())
        };
        self.set_text(SOURCE, &label);
        let _ = self.commands.send(Command::Scan { generation, source });
    }

    /// Vide la liste et périme la lecture en cours ; renvoie le nouveau numéro.
    fn reset_scan(&self) -> u64 {
        let generation = self.shared.generation.fetch_add(1, Ordering::Relaxed) + 1;
        let page = {
            let mut st = self.state.borrow_mut();
            st.scan = Scan::Running(0);
            st.files.clear();
            st.tree = DateTree::default();
            st.page
        };
        self.fill_tree();
        if page == Page::Photos {
            self.update_photos();
        }
        generation
    }

    fn fill_tree(&self) {
        let hwnd = self.item(TREE);
        let rows: Vec<(Option<usize>, String, Check)> = {
            let st = self.state.borrow();
            let nodes = st.tree.nodes.iter();
            nodes.map(|n| (n.parent, self.node_text(n.kind, n.count, n.bytes), n.check)).collect()
        };
        unsafe {
            SendMessageW(hwnd, WM_SETREDRAW, Some(WPARAM(0)), None);
            self.send(TREE, TVM_DELETEITEM, 0, TVI_ROOT.0);
            let mut items: Vec<HTREEITEM> = Vec::with_capacity(rows.len());
            for (index, (parent, text, check)) in rows.into_iter().enumerate() {
                let mut wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
                let insert = TVINSERTSTRUCTW {
                    hParent: parent.map_or(TVI_ROOT, |p| items[p]),
                    hInsertAfter: TVI_LAST,
                    Anonymous: TVINSERTSTRUCTW_0 {
                        item: TVITEMW {
                            mask: TVIF_TEXT | TVIF_PARAM | TVIF_STATE,
                            pszText: windows::core::PWSTR(wide.as_mut_ptr()),
                            lParam: LPARAM(index as isize),
                            state: check_state(check),
                            stateMask: TVIS_STATEIMAGEMASK,
                            ..Default::default()
                        },
                    },
                };
                items.push(HTREEITEM(self.send(TREE, TVM_INSERTITEMW, 0, (&raw const insert) as isize)));
            }
            if let Some(root) = items.first() {
                self.send(TREE, TVM_EXPAND, TVE_EXPAND.0 as usize, root.0);
            }
            SendMessageW(hwnd, WM_SETREDRAW, Some(WPARAM(1)), None);
            let _ = InvalidateRect(Some(hwnd), None, true);
            self.state.borrow_mut().items = items;
        }
    }

    fn node_text(&self, kind: Kind, count: usize, bytes: u64) -> String {
        let label = match kind {
            Kind::All => self.tr.get("filter_all").to_owned(),
            Kind::Unknown => self.tr.get("filter_unknown").to_owned(),
            Kind::Year(y) => y.to_string(),
            Kind::Month(_, m) => self.tr.month(m).to_owned(),
            Kind::Day(d) => d.day.to_string(),
        };
        let (n, size) = (self.tr.number(count as u64), self.tr.size(bytes as f64));
        self.tr.fmt("filter_item", &[("label", &label), ("n", &n), ("size", &size)])
    }

    fn toggle(&self, index: usize) {
        let states: Vec<(HTREEITEM, Check)> = {
            let mut st = self.state.borrow_mut();
            if index >= st.tree.nodes.len() {
                return;
            }
            st.tree.toggle(index);
            st.items.iter().copied().zip(st.tree.nodes.iter().map(|n| n.check)).collect()
        };
        for (item, check) in states {
            let item = TVITEMW {
                mask: TVIF_HANDLE | TVIF_STATE,
                hItem: item,
                state: check_state(check),
                stateMask: TVIS_STATEIMAGEMASK,
                ..Default::default()
            };
            self.send(TREE, TVM_SETITEMW, 0, (&raw const item) as isize);
        }
        self.update_photos();
    }

    fn notify(&self, lp: LPARAM) -> isize {
        let header = unsafe { &*(lp.0 as *const NMHDR) };
        if header.idFrom != TREE as usize {
            return 0;
        }
        match header.code {
            NM_CLICK | NM_DBLCLK => {
                let position = unsafe { GetMessagePos() };
                let mut hit = TVHITTESTINFO {
                    pt: POINT {
                        x: i32::from(position as i16),
                        y: i32::from((position >> 16) as i16),
                    },
                    ..Default::default()
                };
                let _ = unsafe { ScreenToClient(header.hwndFrom, &mut hit.pt) };
                self.send(TREE, TVM_HITTEST, 0, (&raw mut hit) as isize);
                if (hit.flags & TVHT_ONITEMSTATEICON).0 == 0 {
                    return 0;
                }
                self.toggle_item(hit.hItem);
            }
            TVN_KEYDOWN => {
                let key = unsafe { &*(lp.0 as *const NMTVKEYDOWN) }.wVKey;
                if key != VK_SPACE.0 {
                    return 0;
                }
                self.toggle_item(HTREEITEM(self.send(TREE, TVM_GETNEXTITEM, TVGN_CARET as usize, 0)));
            }
            _ => return 0,
        }
        // Événement traité : le contrôle ne doit pas y réagir à son tour.
        unsafe { SetWindowLongPtrW(self.hwnd, WINDOW_LONG_PTR_INDEX(0), 1) }; // DWLP_MSGRESULT
        1
    }

    fn toggle_item(&self, item: HTREEITEM) {
        let index = self.state.borrow().items.iter().position(|i| *i == item);
        if let Some(index) = index {
            self.toggle(index);
        }
    }

    /// Met à jour les textes et le bouton de l'écran de choix des photos.
    fn update_photos(&self) {
        let (hint, summary, ready) = {
            let st = self.state.borrow();
            let folder = st.source_label.as_str();
            let (count, bytes) = st.tree.selected();
            match &st.scan {
                Scan::Running(n) => {
                    let n = self.tr.number(*n as u64);
                    (self.tr.fmt("filter_scanning", &[("folder", folder), ("n", &n)]), String::new(), false)
                }
                Scan::Failed(e) => {
                    (self.tr.fmt("filter_failed", &[("folder", folder), ("error", e)]), String::new(), false)
                }
                Scan::Done if st.files.is_empty() => {
                    (self.tr.fmt("filter_empty", &[("folder", folder)]), String::new(), false)
                }
                Scan::Done => (
                    self.tr.fmt("filter_hint", &[("folder", folder)]),
                    self.tr.fmt(
                        "filter_summary",
                        &[
                            ("n", &self.tr.number(count as u64)),
                            ("total", &self.tr.number(st.files.len() as u64)),
                            ("size", &self.tr.size(bytes as f64)),
                            ("action", self.tr.get(self.action().0)),
                        ],
                    ),
                    count > 0,
                ),
            }
        };
        self.set_text(FILTER_HINT, &hint);
        self.set_text(SUMMARY, &summary);
        self.enable(NEXT, ready);
    }

    // --- Copie --------------------------------------------------------------

    fn start_copy(&self) {
        let (files, source) = {
            let mut st = self.state.borrow_mut();
            let files: Vec<MediaFile> =
                st.files.iter().filter(|f| st.tree.is_selected(f.day)).cloned().collect();
            if files.is_empty() {
                return;
            }
            let now = Instant::now();
            st.progress = Progress { files_total: files.len(), ..Default::default() };
            st.started = now;
            st.sampled = (now, 0);
            (files, st.source.clone())
        };
        let layout = self.send(LAYOUT, CB_GETCURSEL, 0, 0).max(0) as usize;
        self.send(PROGRESS, PBM_SETRANGE32, 0, files.len() as isize);
        let _ = self.commands.send(Command::Copy {
            files,
            source,
            destination: self.destination(),
            action: self.action().1,
            layout: LAYOUTS[layout].1,
        });
        self.show_speed(0.0);
        self.show_progress();
        self.show(Page::Copy);
        unsafe { SetTimer(Some(self.hwnd), TIMER, TIMER_MS, None) };
    }

    fn show_progress(&self) {
        let p = self.state.borrow().progress;
        let number = |n: usize| self.tr.number(n as u64);
        self.send(PROGRESS, PBM_SETPOS, p.files_done, 0);
        self.set_text(REMAINING, &self.tr.fmt("copy_remaining", &[("n", &number(p.files_total - p.files_done))]));
        self.set_text(TOTAL, &self.tr.fmt("copy_total", &[("n", &number(p.files_total))]));
    }

    fn show_speed(&self, speed: f64) {
        self.set_text(SPEED, &self.tr.fmt("copy_speed", &[("speed", &self.tr.speed(speed))]));
    }

    /// Mesure le débit ; la valeur affichée est lissée sur deux secondes.
    fn sample(&self) {
        let shown = {
            let mut st = self.state.borrow_mut();
            let (now, bytes) = (Instant::now(), st.progress.bytes_done);
            let (last, before) = st.sampled;
            let seconds = now.duration_since(last).as_secs_f64().max(0.001);
            let speed = bytes.saturating_sub(before) as f64 / seconds;
            st.sampled = (now, bytes);
            st.elapsed = st.started.elapsed().as_secs();
            st.history.push(speed);
            st.recent.push(speed);
            if st.recent.len() > 4 {
                st.recent.remove(0);
            }
            st.recent.iter().sum::<f64>() / st.recent.len() as f64
        };
        self.show_speed(shown);
        self.redraw(GRAPH);
    }

    /// Bouton Annuler/Fermer, touche Échap et croix de fermeture.
    fn stop_or_close(&self, close: bool) {
        let copying = {
            let st = self.state.borrow();
            st.page == Page::Copy && !st.finished
        };
        if copying {
            let text = self.tr.get("copy_cancel_confirm");
            if self.message_box(text, MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2) != IDYES {
                return;
            }
            // La copie a pu se terminer pendant la question.
            let mut st = self.state.borrow_mut();
            if !st.finished {
                st.closing = close;
                drop(st);
                self.shared.cancel.store(true, Ordering::Relaxed);
                self.enable(NEXT, false);
                return;
            }
            if !close {
                return;
            }
        }
        let _ = unsafe { EndDialog(self.hwnd, 0) };
    }

    fn finish(&self, report: &Report) {
        let _ = unsafe { KillTimer(Some(self.hwnd), TIMER) };
        let (closing, average) = {
            let mut st = self.state.borrow_mut();
            st.finished = true;
            st.complete = !report.cancelled && !report.aborted;
            let seconds = st.started.elapsed().as_secs_f64().max(0.001);
            (st.closing, st.progress.bytes_done as f64 / seconds)
        };
        if closing {
            let _ = unsafe { EndDialog(self.hwnd, 0) };
            return;
        }
        self.show_speed(average);
        self.set_text(RESULT, &report_text(&self.tr, report));
        self.set_text(NEXT, self.tr.get("close"));
        self.enable(NEXT, true);
        self.redraw(STEPS);
        if !report.failed.is_empty() {
            self.message_box(&failures_text(&self.tr, &report.failed, 10), MB_ICONWARNING);
        }
    }

    // --- Dessin ---------------------------------------------------------------

    fn draw(&self, item: &DRAWITEMSTRUCT) {
        let st = self.state.borrow();
        let (dc, rect, font, dpi) = (item.hDC, item.rcItem, self.font.get(), self.dpi.get());
        let stage = st.stage as usize;
        match item.CtlID as i32 {
            STEPS => {
                let last = match self.action().1 {
                    Action::Keep => "step_copy",
                    Action::Delete | Action::MoveToCopied => "step_transfer",
                };
                let keys =
                    ["step_phone", "step_storage", "step_dcim", "step_options", "step_photos", last];
                let labels = keys.map(|k| self.tr.get(k));
                let current = match st.page {
                    Page::Help => stage,
                    Page::Options => 3,
                    Page::Photos => 4,
                    Page::Copy if st.complete => 6,
                    Page::Copy => 5,
                };
                draw::steps(dc, rect, font, dpi, &labels, current);
            }
            PICTURE => draw::picture(dc, rect, font, dpi, &self.pictures[stage]),
            GRAPH => draw::graph(dc, rect, font, dpi, &self.tr, &st.history, st.elapsed),
            _ => {}
        }
    }
}

fn check_state(check: Check) -> TREE_VIEW_ITEM_STATE_FLAGS {
    let image = match check {
        Check::Off => 1,
        Check::On => 2,
        Check::Partial => 3,
    };
    TREE_VIEW_ITEM_STATE_FLAGS(image << 12)
}
