pub(super) const LOADING_PANEL_PATH: &str = "tools/macos/assets/loading-panel.gif";

const LOADING_PANEL_DIGEST: [u8; 32] = [
    0x05, 0x63, 0x2c, 0xea, 0x27, 0x08, 0xd0, 0x23, 0xc6, 0xb0, 0x46, 0xa8, 0x46, 0x98, 0xcb, 0x6c,
    0x9c, 0x5e, 0x89, 0x61, 0x42, 0x6e, 0x8a, 0x00, 0x9c, 0xe7, 0x28, 0x25, 0xc4, 0x42, 0xbf, 0x31,
];

pub(super) fn check_loading_panel(content: &[u8]) -> Vec<String> {
    if blake3::hash(content).as_bytes() == &LOADING_PANEL_DIGEST {
        Vec::new()
    } else {
        vec!["differs from the approved loading animation".to_owned()]
    }
}

#[cfg(test)]
mod tests {
    use super::super::check;
    use super::LOADING_PANEL_PATH;

    #[test]
    fn only_the_approved_animation_at_the_approved_path_passes() {
        let asset = include_bytes!("../../../tools/macos/assets/loading-panel.gif");
        assert!(check(LOADING_PANEL_PATH, asset).is_empty());
        assert!(!check("tools/macos/assets/other.gif", asset).is_empty());

        let mut modified = asset.to_vec();
        modified[12] ^= 1;
        assert!(!check(LOADING_PANEL_PATH, &modified).is_empty());
    }
}
