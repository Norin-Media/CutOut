use cutout_engine::{Engine, Rgb8};
use std::path::PathBuf;

#[test]
fn removes_the_background_from_a_generated_image() {
    let Some(dir) = std::env::var_os("CUTOUT_MODEL_DIR") else {
        panic!("Set CUTOUT_MODEL_DIR to run the model integration test");
    };
    let size = 256usize;
    let mut pixels = Vec::with_capacity(size * size * 3);
    for y in 0..size {
        for x in 0..size {
            let dx = x as i32 - 128;
            let dy = y as i32 - 124;
            let distance = dx * dx + dy * dy;
            let pixel = if distance < 76 * 76 {
                let highlight = ((152 - dx - dy).clamp(0, 255) / 3) as u8;
                [148 + highlight, 24 + highlight, 32 + highlight]
            } else {
                [232, 234, 237]
            };
            pixels.extend_from_slice(&pixel);
        }
    }
    let image = Rgb8::new(size, size, pixels).unwrap();
    let result = Engine::new(PathBuf::from(dir)).unwrap().remove_background(&image).unwrap();
    assert_eq!((result.width, result.height), (size, size));
    assert_eq!(result.alpha.len(), size * size);
    assert!(result.alpha[size / 2 * size + size / 2] > 128);
    assert!(result.alpha[0] < 128);
}
