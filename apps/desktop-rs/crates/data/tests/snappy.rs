use pupitre_data::snappy::decompress;

#[test]
fn expands_literals_and_overlapping_copies() {
    assert_eq!(
        decompress(&[12, 0x08, b'a', b'b', b'c', 0x15, 0x03]).as_deref(),
        Some(b"abcabcabcabc".as_slice())
    );
}

#[test]
fn reads_two_and_four_byte_offsets() {
    assert_eq!(
        decompress(&[6, 0x08, b'x', b'y', b'z', 0x0a, 0x03, 0x00]).as_deref(),
        Some(b"xyzxyz".as_slice())
    );
    assert_eq!(
        decompress(&[6, 0x08, b'x', b'y', b'z', 0x0b, 0x03, 0, 0, 0]).as_deref(),
        Some(b"xyzxyz".as_slice())
    );
}

#[test]
fn reads_a_long_literal() {
    let text = vec![b'q'; 100];
    let encoded = [&[100u8, 60 << 2, 99][..], &text].concat();

    assert_eq!(decompress(&encoded), Some(text));
}

#[test]
fn refuses_a_copy_before_the_start_or_a_wrong_length() {
    assert_eq!(decompress(&[4, 0x05, 0x09]), None);
    assert_eq!(decompress(&[9, 0x08, b'a', b'b', b'c']), None);
}
