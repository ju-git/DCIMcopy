//! Ferme la fenêtre de l'Explorateur que Windows ouvre d'elle-même quand un
//! smartphone vient d'être connecté.
//!
//! Une fenêtre est fermée si elle n'affiche que la racine du smartphone, ne
//! l'affichait pas déjà au lancement, et si la connexion est en cours ou toute
//! récente. L'heure d'apparition d'une fenêtre n'est pas utilisable : Windows 11
//! en garde une d'avance, cachée, qu'il réutilise.

use super::worker::Shared;
use crate::core::device;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, PoisonError};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{
    CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, IDispatch, IServiceProvider,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::{
    IFolderView, IPersistFolder2, IShellBrowser, IShellWindows, IWebBrowserApp, SHGetNameFromIDList,
    SID_STopLevelBrowser, SIGDN_DESKTOPABSOLUTEPARSING, ShellWindows,
};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
use windows::core::{Interface, Result};

const PERIOD: Duration = Duration::from_millis(500);
/// Durée de surveillance une fois le smartphone prêt.
const AFTER: Duration = Duration::from_secs(15);

pub fn watch(shared: Arc<Shared>) {
    std::thread::spawn(move || {
        if device::init_com().is_err() {
            return;
        }
        // Fenêtres du smartphone ouvertes avant DCIMcopy : elles sont laissées.
        let mut kept = phone_windows().unwrap_or_default();
        loop {
            std::thread::sleep(PERIOD);
            let ready: Option<Instant> = *shared.ready.lock().unwrap_or_else(PoisonError::into_inner);
            if ready.is_some_and(|t| t.elapsed() > AFTER) {
                continue;
            }
            let Ok(open) = phone_windows() else { continue };
            kept.retain(|h| open.contains(h));
            for &hwnd in open.difference(&kept) {
                let hwnd = HWND(hwnd as _);
                let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
            }
        }
    });
}

/// Fenêtres dont tous les onglets affichent la racine d'un smartphone.
fn phone_windows() -> Result<HashSet<isize>> {
    let mut windows = HashMap::<isize, bool>::new();
    unsafe {
        let shell: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL)?;
        for index in 0..shell.Count()? {
            let Ok(window) = shell.Item(&VARIANT::from(index)) else { continue };
            // IOleWindow::GetWindow est refusé par Windows depuis ce thread
            // (RPC_E_CANTCALLOUT_ININPUTSYNCCALL) : HWND ne l'est pas.
            let Ok(hwnd) = window.cast::<IWebBrowserApp>().and_then(|app| app.HWND()) else {
                continue;
            };
            let phone = location(&window).is_ok_and(|path| is_phone_root(&path));
            *windows.entry(hwnd.0).or_insert(true) &= phone;
        }
    }
    Ok(windows.into_iter().filter(|(_, phone)| *phone).map(|(hwnd, _)| hwnd).collect())
}

/// Nom interne du dossier affiché.
fn location(window: &IDispatch) -> Result<String> {
    unsafe {
        let browser: IShellBrowser =
            window.cast::<IServiceProvider>()?.QueryService(&SID_STopLevelBrowser)?;
        let view: IFolderView = browser.QueryActiveShellView()?.cast()?;
        let folder: IPersistFolder2 = view.GetFolder()?;
        let pidl = folder.GetCurFolder()?;
        let name = SHGetNameFromIDList(pidl, SIGDN_DESKTOPABSOLUTEPARSING);
        CoTaskMemFree(Some(pidl as _));
        Ok(device::take(name?))
    }
}

/// Racine d'un appareil portable USB : `::{…}\\\?\usb#vid_…#{…}`, sans la suite
/// `\…` des dossiers qu'il contient. Un lecteur, lui, a une lettre.
fn is_phone_root(path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    path.split_once(r"\\?\usb#").is_some_and(|(_, device)| !device.contains('\\'))
}
