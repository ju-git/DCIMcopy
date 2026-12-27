#![windows_subsystem = "windows"]

fn main() {
    dcimcopy::gui::run(dcimcopy::i18n::Tr::from_args());
}
