use super::*;

#[test]
fn crc32_is_the_ieee_check() {
    assert_eq!(crc32(b""), 0);
    assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
}

#[test]
fn deflated_bytes_inflate_back() {
    let samples: Vec<Vec<u8>> = vec![
        Vec::new(),
        b"a".to_vec(),
        b"hello hello hello hello".to_vec(),
        (0..=255u8).collect(),
        (0..70_000u32).map(|i| (i * 7 % 251) as u8).collect(),
        b"ab".repeat(40_000),
        // (More than is kept to copy repeats from, so the oldest is handed on while repeats still reach back)
        (0..400_000u32).map(|i| (i * 7 % 251) as u8).chain((0..200_000u32).map(|i| (i % 7) as u8)).collect(),
    ];
    for data in samples {
        let packed = deflate(&data);
        assert_eq!(inflate(&packed).unwrap(), data);
    }
    // (Repeats are found: a long run is far smaller)
    assert!(deflate(&b"x".repeat(10_000)).len() < 100);
}

/// Bytes zlib compressed with its dynamic codes, and as a stored block, read back.
#[test]
fn inflates_dynamic_and_stored_blocks_made_elsewhere() {
    let dynamic = [
        0x0d, 0x8a, 0xb1, 0x09, 0x00, 0x30, 0x0c, 0xc3, 0x5e, 0xe9, 0x6b, 0x1e, 0x04, 0xe9, 0x52, 0x43, 0xe2, 0xff, 0x69, 0x2c, 0xd0, 0x22, 0x4b, 0x2c, 0x56, 0x89, 0x2a, 0x08, 0xbe, 0x9c,
        0xb7, 0x1a, 0x76, 0x19, 0xb7, 0x3b, 0x83, 0xc5, 0x03, 0xb5, 0x51, 0x0e, 0x92, 0x36, 0x6a, 0xff, 0x9c, 0x4b, 0x9c, 0xd9, 0xc8, 0x07,
    ];
    assert_eq!(inflate(&dynamic).unwrap(), b"aaeaeaoahaehheeteoie noieseeeetsorortseoaeneearoeat eaaaeeeaheee ietotsneee");
    let stored = [0x01, 0x0c, 0x00, 0xf3, 0xff, 0x73, 0x74, 0x6f, 0x72, 0x65, 0x64, 0x20, 0x62, 0x79, 0x74, 0x65, 0x73];
    assert_eq!(inflate(&stored).unwrap(), b"stored bytes");
}

#[test]
fn damaged_compressed_data_is_refused() {
    assert!(inflate(&[]).is_err());
    assert!(inflate(&[0x07]).is_err());
    // (A stored block whose length's complement doesn't match)
    assert!(inflate(&[0x01, 0x02, 0x00, 0x00, 0x00, b'a', b'b']).is_err());
    // (A distance reaching back before the start)
    let mut w = BitWriter { out: Vec::new(), held: 0, count: 0 };
    w.put(1, 1);
    w.put(1, 2);
    w.literal(257);
    w.code(0, 5);
    w.literal(256);
    assert!(inflate(&w.finish()).is_err());
}

/// A zip PowerShell's Compress-Archive made of a folder `d` with a.txt and b.txt.
const PWSH_ZIP: [u8; 261] = [
    0x50, 0x4b, 0x03, 0x04, 0x14, 0x00, 0x00, 0x00, 0x08, 0x00, 0xca, 0x6a, 0x8a, 0x5d, 0x53, 0x48, 0x02, 0x8e, 0x19, 0x00, 0x00, 0x00, 0x26, 0x00, 0x00, 0x00, 0x07, 0x00, 0x00, 0x00,
    0x64, 0x2f, 0x61, 0x2e, 0x74, 0x78, 0x74, 0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0x57, 0xc8, 0x40, 0x27, 0x75, 0x14, 0x8a, 0x13, 0x33, 0x53, 0x14, 0x4a, 0x32, 0x52, 0x15, 0xaa, 0x32, 0x0b,
    0xb8, 0x00, 0x50, 0x4b, 0x03, 0x04, 0x14, 0x00, 0x00, 0x00, 0x08, 0x00, 0xca, 0x6a, 0x8a, 0x5d, 0x42, 0x55, 0xc8, 0xd5, 0x22, 0x00, 0x00, 0x00, 0x2c, 0x01, 0x00, 0x00, 0x07, 0x00,
    0x00, 0x00, 0x64, 0x2f, 0x62, 0x2e, 0x74, 0x78, 0x74, 0x4b, 0xcc, 0xc8, 0x2f, 0x4b, 0xce, 0x2a, 0xac, 0x48, 0xcd, 0x29, 0xae, 0x4a, 0xcf, 0x2b, 0x4d, 0xca, 0x2c, 0x28, 0x4f, 0xc9,
    0x2e, 0xaa, 0x4c, 0xcb, 0x2d, 0x49, 0x1c, 0x95, 0x29, 0x41, 0x0d, 0x03, 0x00, 0x50, 0x4b, 0x01, 0x02, 0x14, 0x03, 0x14, 0x00, 0x00, 0x00, 0x08, 0x00, 0xca, 0x6a, 0x8a, 0x5d, 0x53,
    0x48, 0x02, 0x8e, 0x19, 0x00, 0x00, 0x00, 0x26, 0x00, 0x00, 0x00, 0x07, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xa4, 0x81, 0x00, 0x00, 0x00, 0x00, 0x64,
    0x2f, 0x61, 0x2e, 0x74, 0x78, 0x74, 0x50, 0x4b, 0x01, 0x02, 0x14, 0x03, 0x14, 0x00, 0x00, 0x00, 0x08, 0x00, 0xca, 0x6a, 0x8a, 0x5d, 0x42, 0x55, 0xc8, 0xd5, 0x22, 0x00, 0x00, 0x00,
    0x2c, 0x01, 0x00, 0x00, 0x07, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xa4, 0x81, 0x3e, 0x00, 0x00, 0x00, 0x64, 0x2f, 0x62, 0x2e, 0x74, 0x78, 0x74, 0x50,
    0x4b, 0x05, 0x06, 0x00, 0x00, 0x00, 0x00, 0x02, 0x00, 0x02, 0x00, 0x6a, 0x00, 0x00, 0x00, 0x85, 0x00, 0x00, 0x00, 0x00, 0x00,
];

#[test]
fn reads_a_zip_powershell_made() {
    let entries = read(&PWSH_ZIP).unwrap();
    let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["d/a.txt", "d/b.txt"]);
    assert_eq!(entries[0].data, b"hello hello hello hello, said the zip\n");
    let b: String = (0..300).map(|i| (b'a' + (i * 7 % 26) as u8) as char).collect();
    assert_eq!(entries[1].data, b.as_bytes());
    // (Its time: 2026-12-10 13:22:20, local)
    let (time, date) = dos_time(entries[0].modified);
    assert_eq!((time, date), (0x6aca, 0x5d8a));
}

#[test]
fn a_zip_written_reads_back() {
    let entries = vec![
        Entry { name: "top/".into(), data: Vec::new(), modified: 1_765_370_000 },
        Entry { name: "top/a.txt".into(), data: b"alpha ".repeat(50), modified: 1_765_370_002 },
        Entry { name: "b.bin".into(), data: vec![0, 1, 2, 255], modified: 1_765_370_004 },
    ];
    for store in [false, true] {
        let zip = write(&entries, store).unwrap();
        assert_eq!(read(&zip).unwrap(), entries);
    }
    // (Compressed only when that makes it smaller)
    assert!(write(&entries, false).unwrap().len() < write(&entries, true).unwrap().len());
}

#[test]
fn damaged_zips_are_refused() {
    assert_eq!(read(b"not a zip").unwrap_err(), "it isn't a zip");
    let mut damaged = PWSH_ZIP;
    damaged[40] ^= 0xff;
    assert!(read(&damaged).unwrap_err().starts_with("d/a.txt"));
    let mut big = PWSH_ZIP;
    // (A size of 0xFFFFFFFF in the list of files: Zip64)
    big[0x85 + 20..0x85 + 24].copy_from_slice(&[0xff; 4]);
    assert!(read(&big).unwrap_err().contains("Zip64"));
}

#[test]
fn dos_times_go_both_ways() {
    for secs in [315_532_800, 1_000_000_000, 1_765_370_000, 4_000_000_000] {
        let (time, date) = dos_time(secs);
        assert_eq!(from_dos_time(time, date), secs - secs % 2);
    }
}

/// The offset of a zip's first entry in its list of files.
fn central(zip: &[u8]) -> usize {
    (0..zip.len() - 4).find(|&at| zip[at..at + 4] == [0x50, 0x4b, 0x01, 0x02]).unwrap()
}

/// A file whose compressed bytes unpack to far more than the size its zip gives (a zip bomb) was unpacked whole
/// before its size was checked, so a small archive could fill the memory; now no more than its size is unpacked.
#[test]
fn a_file_unpacking_to_more_than_its_size_stops_at_its_size() {
    let entries = vec![Entry { name: "bomb.bin".into(), data: vec![0; 2_000_000], modified: 1_765_370_000 }];
    let mut zip = write(&entries, false).unwrap();
    assert!(zip.len() < 20_000);
    let at = central(&zip);
    zip[at + 24..at + 28].copy_from_slice(&1000u32.to_le_bytes());
    let listed = list(&zip).unwrap();
    assert_eq!(listed[0].size, 1000);
    let mut handed = 0;
    let error = unpack(&zip, &listed[0], &mut |piece| {
        handed += piece.len();
        Ok(())
    })
    .unwrap_err();
    assert_eq!(error, "bomb.bin is damaged (its check doesn't match)");
    assert!(handed <= 1000, "{handed} bytes were unpacked");
    assert!(read(&zip).is_err());
}

/// A zip of 65,535 entries or more, or of 4 GB or more, needs Zip64: its count was cut to 16 bits, so the zip
/// written was damaged and lost files; now it's refused.
#[test]
fn a_zip_needing_zip64_is_refused_rather_than_written_damaged() {
    let many: Vec<Entry> = (0..65_535).map(|i| Entry { name: format!("{i}/"), data: Vec::new(), modified: 1_765_370_000 }).collect();
    assert!(write(&many, true).unwrap_err().contains("65,535 or more needs Zip64"));
    assert_eq!(read(&write(&many[..10], true).unwrap()).unwrap().len(), 10);
}
