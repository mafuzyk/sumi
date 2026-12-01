use std::io::BufReader;
use std::time::{SystemTime, UNIX_EPOCH};

use sumi_core::CanvasSession;
use sumi_engine::native;

// Saved using the installed Windows Sumi 0.1.3, from a 240×180 PNG with an ivory
// background and a dark blue ellipse and diagonal.
const LEGACY_PACKAGE: &[u8] = include_bytes!("fixtures/sumi-0.1.3.sumi");

#[test]
fn a_sumi_0_1_3_package_keeps_its_layers_when_saved_to_the_gallery() {
    let legacy = native::read(LEGACY_PACKAGE).unwrap();
    assert_eq!((legacy.document.width(), legacy.document.height()), (240, 180));
    assert_eq!(legacy.document.layers().len(), 1);
    assert_eq!(legacy.pixels.len(), 1);
    let (id, legacy_pixels) = legacy.pixels.first().unwrap();
    assert!(legacy_pixels.as_chunks::<4>().0.windows(2).any(|neighbors| neighbors[0] != neighbors[1]));

    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let root = std::env::temp_dir().join(format!("sumi-013-roundtrip-{}-{stamp}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let from = root.join("original.sumi");
    std::fs::write(&from, LEGACY_PACKAGE).unwrap();
    let gallery = root.join("artwork");
    let path = gallery.to_string_lossy().into_owned();
    let session = CanvasSession::open_package(from.to_string_lossy().into_owned()).unwrap();
    session.save(path.clone()).unwrap();
    let reopened = CanvasSession::open(path).unwrap();
    assert_eq!(reopened.name(), legacy.name);
    assert_eq!(reopened.layers().len(), legacy.document.layers().len());

    let layer = gallery.join("layers").join(format!("{}.png", id.0));
    let file = std::fs::File::open(layer).unwrap();
    let mut decoder = png::Decoder::new(BufReader::new(file)).read_info().unwrap();
    let mut pixels = vec![0; legacy_pixels.len()];
    let stored = decoder.next_frame(&mut pixels).unwrap();
    assert_eq!((stored.width, stored.height), (240, 180));
    assert_eq!(&pixels[..stored.buffer_size()], legacy_pixels.as_slice());
    assert_eq!(std::fs::read(from).unwrap(), LEGACY_PACKAGE);
    drop(decoder);
    std::fs::remove_dir_all(root).unwrap();
}
