//! Vérifie les traductions et embarque l'icône et le manifeste, sans
//! dépendance : le fichier .res est écrit ici et passé à l'éditeur de liens.

use std::collections::{BTreeMap, BTreeSet};
use std::{env, fs, path::Path};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets");
    println!("cargo:rerun-if-changed=locales");
    check_locales();

    let res = Path::new(&env::var("OUT_DIR").unwrap()).join("app.res");
    fs::write(&res, resources()).unwrap();
    println!("cargo:rustc-link-arg-bins={}", res.display());
}

/// Clés d'un fichier de langue, avec leurs paramètres `{…}`.
fn keys(path: &Path) -> BTreeMap<String, BTreeSet<String>> {
    let text = fs::read_to_string(path).unwrap();
    text.lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| {
            let params = v.split('{').skip(1).filter_map(|p| p.split_once('}'));
            (k.trim().to_owned(), params.map(|(name, _)| name.to_owned()).collect())
        })
        .collect()
}

fn check_locales() {
    let reference = keys(Path::new("locales/en.lang"));
    for entry in fs::read_dir("locales").unwrap() {
        let path = entry.unwrap().path();
        let found = keys(&path);
        for key in reference.keys().chain(found.keys()) {
            assert!(
                reference.get(key) == found.get(key),
                "{} : la clé « {key} » manque ou ses paramètres diffèrent de en.lang",
                path.display()
            );
        }
    }
}

fn resources() -> Vec<u8> {
    const ICON: u16 = 3;
    const GROUP_ICON: u16 = 14;
    const MANIFEST: u16 = 24;

    let mut out = Vec::new();
    add(&mut out, 0, 0, &[]); // en-tête obligatoire du format .res
    let ico = fs::read("assets/dcimcopy.ico").unwrap();
    let count = usize::from(u16::from_le_bytes([ico[4], ico[5]]));
    let mut group = ico[..6].to_vec();
    for i in 0..count {
        let entry = &ico[6 + i * 16..][..16];
        let field = |at: usize| u32::from_le_bytes(entry[at..at + 4].try_into().unwrap()) as usize;
        let id = i as u16 + 1;
        add(&mut out, ICON, id, &ico[field(12)..][..field(8)]);
        group.extend_from_slice(&entry[..12]);
        group.extend_from_slice(&id.to_le_bytes());
    }
    add(&mut out, GROUP_ICON, 1, &group);
    add(&mut out, MANIFEST, 1, &fs::read("assets/app.manifest").unwrap());
    out
}

fn add(out: &mut Vec<u8>, kind: u16, name: u16, data: &[u8]) {
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(32u32.to_le_bytes());
    for value in [0xFFFFu16, kind, 0xFFFF, name] {
        out.extend(value.to_le_bytes());
    }
    out.extend([0u8; 16]); // version, indicateurs, langue neutre
    out.extend_from_slice(data);
    out.resize(out.len().next_multiple_of(4), 0);
}
