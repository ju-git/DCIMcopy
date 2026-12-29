//! Accès au smartphone par l'API Windows Portable Devices (protocole MTP).

use super::error::{Error, Result};
use super::{date::Day, usb};
use std::mem::ManuallyDrop;
use windows::Win32::Devices::PortableDevices::*;
use windows::Win32::Foundation::{E_FAIL, E_OUTOFMEMORY, GENERIC_READ, GENERIC_WRITE, PROPERTYKEY, S_OK};
use windows::Win32::Storage::FileSystem::SECURITY_IMPERSONATION;
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PROPVARIANT_0_0};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemAlloc, CoTaskMemFree, IStream, STGM_READ,
};
use windows::Win32::System::Variant::{VT_DATE, VT_ERROR, VT_LPWSTR};
use windows::core::{GUID, HRESULT, HSTRING, PWSTR};

/// Dossier de DCIM recevant, sur le smartphone, les photos déjà copiées.
pub const COPIED: &str = "COPIED_TO_PC";
pub const DCIM: &str = "DCIM";
const DEFAULT_SOURCE: &str = "Camera";

pub enum Probe {
    NoDevice,
    NoStorage,
    NoDcim,
    /// Smartphone et son dossier source par défaut.
    Ready(Phone, Folder),
}

/// Dossier source sur le smartphone.
#[derive(Clone, Debug)]
pub struct Folder {
    /// Chemin affiché, par exemple `DCIM\Camera`.
    pub label: String,
    id: String,
    storage_id: String,
}

#[derive(Clone, Debug)]
pub struct MediaFile {
    pub(super) id: String,
    pub name: String,
    pub size: Option<u64>,
    pub modified: Option<f64>,
    pub day: Day,
}

pub struct Phone {
    pnp_id: String,
    device: IPortableDevice,
    content: IPortableDeviceContent,
    props: IPortableDeviceProperties,
}

struct Object {
    id: String,
    name: String,
    folder: bool,
    storage: bool,
    size: Option<u64>,
    modified: Option<f64>,
}

/// Cherche le smartphone le plus avancé dans les étapes de connexion.
/// COM doit être initialisé sur le thread appelant.
pub fn probe() -> Result<Probe> {
    let mut best = Probe::NoDevice;
    for id in device_ids()? {
        let Ok(Some(phone)) = Phone::open(&id) else { continue };
        let storages = phone.storages().unwrap_or_default();
        if let Some(folder) = phone.default_source(&storages) {
            return Ok(Probe::Ready(phone, folder));
        }
        if !storages.is_empty() {
            best = Probe::NoDcim;
        } else if matches!(best, Probe::NoDevice) {
            best = Probe::NoStorage;
        }
    }
    if matches!(best, Probe::NoDevice) && usb::adb_interface_present() {
        best = Probe::NoStorage;
    }
    Ok(best)
}

fn device_ids() -> Result<Vec<String>> {
    unsafe {
        let manager: IPortableDeviceManager =
            CoCreateInstance(&PortableDeviceManager, None, CLSCTX_INPROC_SERVER)?;
        manager.RefreshDeviceList()?;
        let mut count = 0;
        manager.GetDevices(std::ptr::null_mut(), &mut count)?;
        if count == 0 {
            return Ok(Vec::new());
        }
        let mut ids = vec![PWSTR::null(); count as usize];
        manager.GetDevices(ids.as_mut_ptr(), &mut count)?;
        Ok(ids.into_iter().map(|p| take(p)).filter(|s| !s.is_empty()).collect())
    }
}

/// Copie puis libère une chaîne allouée par COM.
pub(crate) fn take(p: PWSTR) -> String {
    if p.is_null() {
        return String::new();
    }
    unsafe {
        let s = String::from_utf16_lossy(p.as_wide());
        CoTaskMemFree(Some(p.0 as _));
        s
    }
}

fn keys(list: &[PROPERTYKEY]) -> Result<IPortableDeviceKeyCollection> {
    unsafe {
        let keys: IPortableDeviceKeyCollection =
            CoCreateInstance(&PortableDeviceKeyCollection, None, CLSCTX_INPROC_SERVER)?;
        for key in list {
            keys.Add(key)?;
        }
        Ok(keys)
    }
}

fn values() -> Result<IPortableDeviceValues> {
    Ok(unsafe { CoCreateInstance(&PortableDeviceValues, None, CLSCTX_INPROC_SERVER)? })
}

fn string(values: &IPortableDeviceValues, key: &PROPERTYKEY) -> String {
    unsafe { values.GetStringValue(key) }.map(take).unwrap_or_default()
}

/// Les méthodes Delete et Move attendent des `VT_LPWSTR`.
fn id_list(id: &str) -> Result<IPortableDevicePropVariantCollection> {
    let wide: Vec<u16> = id.encode_utf16().chain([0]).collect();
    unsafe {
        let list: IPortableDevicePropVariantCollection =
            CoCreateInstance(&PortableDevicePropVariantCollection, None, CLSCTX_INPROC_SERVER)?;
        let mem = CoTaskMemAlloc(wide.len() * 2) as *mut u16;
        if mem.is_null() {
            return Err(windows::core::Error::from(E_OUTOFMEMORY).into());
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), mem, wide.len());
        let mut value = PROPVARIANT::default();
        let mut inner = PROPVARIANT_0_0 { vt: VT_LPWSTR, ..Default::default() };
        inner.Anonymous.pwszVal = PWSTR(mem);
        value.Anonymous.Anonymous = ManuallyDrop::new(inner);
        // `value` libère `mem` à sa destruction ; la collection en garde une copie.
        list.Add(&value)?;
        Ok(list)
    }
}

/// Delete et Move peuvent réussir globalement en signalant un échec par objet.
fn check(results: Option<IPortableDevicePropVariantCollection>) -> Result<()> {
    let Some(results) = results else { return Ok(()) };
    unsafe {
        let mut count = 0u32;
        results.GetCount(&mut count)?;
        for i in 0..count {
            let mut value = PROPVARIANT::default();
            results.GetAt(i, &raw mut value)?;
            let inner = &value.Anonymous.Anonymous;
            if inner.vt == VT_ERROR {
                HRESULT(inner.Anonymous.scode).ok()?;
            }
        }
    }
    Ok(())
}

impl Phone {
    /// Ouvre l'appareil ; `None` s'il ne s'agit pas d'un smartphone Android.
    fn open(pnp_id: &str) -> Result<Option<Self>> {
        const TYPE_CAMERA: u32 = 1;
        unsafe {
            let device: IPortableDevice =
                CoCreateInstance(&PortableDeviceFTM, None, CLSCTX_INPROC_SERVER)?;
            let client = values()?;
            client.SetStringValue(&WPD_CLIENT_NAME, windows::core::w!("DCIMcopy"))?;
            client.SetUnsignedIntegerValue(&WPD_CLIENT_MAJOR_VERSION, 0)?;
            client.SetUnsignedIntegerValue(&WPD_CLIENT_MINOR_VERSION, 1)?;
            client.SetUnsignedIntegerValue(&WPD_CLIENT_REVISION, 0)?;
            client.SetUnsignedIntegerValue(
                &WPD_CLIENT_SECURITY_QUALITY_OF_SERVICE,
                SECURITY_IMPERSONATION.0,
            )?;
            client.SetUnsignedIntegerValue(
                &WPD_CLIENT_DESIRED_ACCESS,
                GENERIC_READ.0 | GENERIC_WRITE.0,
            )?;
            device.Open(&HSTRING::from(pnp_id), &client)?;
            let content = device.Content()?;
            let props = content.Properties()?;
            let info = props.GetValues(
                WPD_DEVICE_OBJECT_ID,
                &keys(&[
                    WPD_DEVICE_PROTOCOL,
                    WPD_DEVICE_TYPE,
                    WPD_DEVICE_MANUFACTURER,
                ])?,
            )?;
            // Clés USB (MSC), iPhone (PTP) et appareils photo sont écartés.
            let android = string(&info, &WPD_DEVICE_PROTOCOL).to_ascii_uppercase().starts_with("MTP")
                && !string(&info, &WPD_DEVICE_MANUFACTURER).to_ascii_lowercase().contains("apple")
                && info.GetUnsignedIntegerValue(&WPD_DEVICE_TYPE).unwrap_or(0) != TYPE_CAMERA;
            if !android {
                return Ok(None);
            }
            let pnp_id = pnp_id.to_owned();
            Ok(Some(Self { pnp_id, device, content, props }))
        }
    }

    /// Identifiant de l'appareil dans Windows.
    pub fn id(&self) -> &str {
        &self.pnp_id
    }

    /// Stockages accessibles ; aucun si le transfert de fichiers est désactivé.
    fn storages(&self) -> Result<Vec<Object>> {
        Ok(self.children("DEVICE", false, |_| true)?.into_iter().filter(|o| o.storage).collect())
    }

    /// Premier DCIM\Camera trouvé, sinon premier DCIM.
    fn default_source(&self, storages: &[Object]) -> Option<Folder> {
        let mut fallback = None;
        for storage in storages {
            let prefix =
                if storages.len() > 1 { format!("{}\\", storage.name) } else { String::new() };
            let Ok(Some(dcim)) = self.subfolder(&storage.id, DCIM) else { continue };
            let label = format!("{prefix}{}", dcim.name);
            let storage_id = storage.id.clone();
            if let Ok(Some(camera)) = self.subfolder(&dcim.id, DEFAULT_SOURCE) {
                let label = format!("{label}\\{}", camera.name);
                return Some(Folder { label, id: camera.id, storage_id });
            }
            fallback.get_or_insert(Folder { label, id: dcim.id, storage_id });
        }
        fallback
    }

    /// Retrouve un dossier d'après les noms affichés par Windows, en partant
    /// du nom du stockage.
    pub fn resolve(&self, path: &[String]) -> Result<Folder> {
        let (first, rest) = path.split_first().ok_or(Error::SourceNotFound)?;
        let mut storages = self.storages()?;
        // Windows peut nommer le stockage autrement : à défaut de nom
        // identique, le chemin doit exister dans un seul stockage.
        if storages.iter().any(|s| s.name == *first) {
            storages.retain(|s| s.name == *first);
        }
        let mut found = Vec::new();
        for storage in &storages {
            if let Some(id) = self.descend(&storage.id, rest)? {
                found.push((id, storage.id.clone()));
            }
        }
        match (found.pop(), found.is_empty()) {
            (Some((id, storage_id)), true) => Ok(Folder { label: path.join("\\"), id, storage_id }),
            _ => Err(Error::SourceNotFound),
        }
    }

    fn descend(&self, from: &str, path: &[String]) -> Result<Option<String>> {
        let mut id = from.to_owned();
        for name in path {
            match self.subfolder(&id, name)? {
                Some(folder) => id = folder.id,
                None => return Ok(None),
            }
        }
        Ok(Some(id))
    }

    fn subfolder(&self, parent: &str, name: &str) -> Result<Option<Object>> {
        let children = self.children(parent, false, |_| true)?;
        Ok(children.into_iter().find(|o| o.folder && o.name.eq_ignore_ascii_case(name)))
    }

    /// Revérifie les deux premières étapes : smartphone branché et stockage accessible.
    pub fn is_ready(&self) -> bool {
        device_ids().is_ok_and(|ids| ids.contains(&self.pnp_id))
            && self.storages().is_ok_and(|s| !s.is_empty())
    }

    /// Liste les fichiers du dossier, sans ses sous-dossiers.
    /// `progress` reçoit le nombre d'objets lus et renvoie `false` pour arrêter.
    pub fn list(&self, folder: &Folder, progress: impl FnMut(usize) -> bool) -> Result<Vec<MediaFile>> {
        let mut files: Vec<MediaFile> = self
            .children(&folder.id, true, progress)?
            .into_iter()
            .filter(|o| !o.folder && !o.name.is_empty() && !o.name.starts_with('.'))
            .map(|o| MediaFile {
                day: Day::from_name(&o.name)
                    .or_else(|| o.modified.and_then(Day::from_ole))
                    .unwrap_or(Day::UNKNOWN),
                id: o.id,
                name: o.name,
                size: o.size,
                modified: o.modified,
            })
            .collect();
        files.sort_by(|a, b| (a.day, &a.name).cmp(&(b.day, &b.name)));
        Ok(files)
    }

    /// Contenu direct d'un objet. Sans `strict`, un élément illisible est
    /// ignoré : il ne doit pas empêcher de trouver un stockage ou un dossier.
    fn children(
        &self,
        parent: &str,
        strict: bool,
        mut progress: impl FnMut(usize) -> bool,
    ) -> Result<Vec<Object>> {
        let keys = keys(&[
            WPD_OBJECT_ORIGINAL_FILE_NAME,
            WPD_OBJECT_NAME,
            WPD_OBJECT_CONTENT_TYPE,
            WPD_FUNCTIONAL_OBJECT_CATEGORY,
            WPD_OBJECT_SIZE,
            WPD_OBJECT_DATE_MODIFIED,
            WPD_OBJECT_DATE_CREATED,
        ])?;
        let mut objects = Vec::new();
        unsafe {
            let list = self.content.EnumObjects(0, &HSTRING::from(parent), None::<&IPortableDeviceValues>)?;
            loop {
                let mut ids = [PWSTR::null(); 64];
                let mut count = 0;
                let status = list.Next(&mut ids, &mut count);
                status.ok()?;
                let ids: Vec<String> = ids[..count as usize].iter().map(|p| take(*p)).collect();
                for id in ids {
                    match self.object(id, &keys) {
                        Ok(object) => objects.push(object),
                        Err(e) if strict => return Err(e),
                        Err(_) => {}
                    }
                }
                if !progress(objects.len()) {
                    return Err(Error::Cancelled);
                }
                if status != S_OK || count == 0 {
                    return Ok(objects);
                }
            }
        }
    }

    fn object(&self, id: String, keys: &IPortableDeviceKeyCollection) -> Result<Object> {
        unsafe {
            let v = self.props.GetValues(&HSTRING::from(&id), keys)?;
            let kind: GUID = v.GetGuidValue(&WPD_OBJECT_CONTENT_TYPE).unwrap_or_default();
            let category = v.GetGuidValue(&WPD_FUNCTIONAL_OBJECT_CATEGORY).unwrap_or_default();
            let mut name = string(&v, &WPD_OBJECT_ORIGINAL_FILE_NAME);
            if name.is_empty() {
                name = string(&v, &WPD_OBJECT_NAME);
            }
            Ok(Object {
                id,
                name,
                folder: kind == WPD_CONTENT_TYPE_FOLDER,
                storage: kind == WPD_CONTENT_TYPE_FUNCTIONAL_OBJECT
                    && category == WPD_FUNCTIONAL_CATEGORY_STORAGE,
                // En MTP, 0xFFFFFFFF signifie « 4 Go ou plus », donc taille inconnue.
                size: v
                    .GetUnsignedLargeIntegerValue(&WPD_OBJECT_SIZE)
                    .ok()
                    .filter(|&s| s != u64::from(u32::MAX)),
                modified: date(&v, &WPD_OBJECT_DATE_MODIFIED)
                    .or_else(|| date(&v, &WPD_OBJECT_DATE_CREATED)),
            })
        }
    }

    /// Ouvre un fichier en lecture ; renvoie aussi la taille de bloc conseillée.
    pub(super) fn read(&self, file: &MediaFile) -> Result<(IStream, usize)> {
        unsafe {
            let (mut block, mut stream) = (0, None);
            self.content.Transfer()?.GetStream(
                &HSTRING::from(&file.id),
                &WPD_RESOURCE_DEFAULT,
                STGM_READ.0,
                &mut block,
                &mut stream,
            )?;
            let stream = stream.ok_or_else(|| windows::core::Error::from(E_FAIL))?;
            Ok((stream, (block as usize).clamp(256 << 10, 4 << 20)))
        }
    }

    pub(super) fn delete(&self, file: &MediaFile) -> Result<()> {
        let mut results = None;
        unsafe {
            self.content.Delete(
                PORTABLE_DEVICE_DELETE_NO_RECURSION.0 as u32,
                &id_list(&file.id)?,
                &mut results,
            )?;
        }
        check(results)
    }

    pub(super) fn move_to(&self, file: &MediaFile, folder_id: &str) -> Result<()> {
        let mut results = None;
        unsafe {
            self.content.Move(&id_list(&file.id)?, &HSTRING::from(folder_id), &mut results)?;
        }
        check(results)
    }

    /// Trouve ou crée DCIM\COPIED_TO_PC sur le stockage du dossier source.
    pub(super) fn copied_folder(&self, source: &Folder) -> Result<String> {
        let dcim = self.find_or_create(&source.storage_id, DCIM)?;
        self.find_or_create(&dcim, COPIED)
    }

    fn find_or_create(&self, parent: &str, name: &str) -> Result<String> {
        if let Some(folder) = self.subfolder(parent, name)? {
            return Ok(folder.id);
        }
        unsafe {
            let v = values()?;
            let name = HSTRING::from(name);
            v.SetStringValue(&WPD_OBJECT_PARENT_ID, &HSTRING::from(parent))?;
            v.SetStringValue(&WPD_OBJECT_NAME, &name)?;
            v.SetStringValue(&WPD_OBJECT_ORIGINAL_FILE_NAME, &name)?;
            v.SetGuidValue(&WPD_OBJECT_CONTENT_TYPE, &WPD_CONTENT_TYPE_FOLDER)?;
            let mut id = PWSTR::null();
            self.content.CreateObjectWithPropertiesOnly(&v, &mut id)?;
            Ok(take(id))
        }
    }
}

impl Drop for Phone {
    fn drop(&mut self) {
        let _ = unsafe { self.device.Close() };
    }
}

fn date(values: &IPortableDeviceValues, key: &PROPERTYKEY) -> Option<f64> {
    unsafe {
        let value = values.GetValue(key).ok()?;
        let inner = &value.Anonymous.Anonymous;
        (inner.vt == VT_DATE).then(|| inner.Anonymous.date)
    }
}

/// Initialise COM pour un thread de travail (sans interface).
pub fn init_com() -> windows::core::Result<()> {
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok() }
}
