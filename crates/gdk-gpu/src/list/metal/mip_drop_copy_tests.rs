use super::super::CopyLocation;
use super::{Recording, copy_texture::CopyTexture};
use crate::resource::{self, PlacedFootprint};
use std::time::Duration;

#[test]
fn copy_texture_region_preserves_omitted_mip_bytes() {
    let m = crate::metal::metal().expect("the explicit-copy fixture requires Metal");
    for (name, format, block_bytes) in [("BC1", 71, 8), ("BC7", 98, 16)] {
        let [source, dest] =
            [(); 2].map(|_| resource::test_texture_with_mips(512, 512, format, 0, 10));
        for (resource, value) in [(source, 0x96), (dest, 0x28)] {
            let (_, base, size) =
                resource::title_texture(resource).expect("fixture's tiled storage");
            // SAFETY: this test owns the full committed texture storage.
            unsafe { std::ptr::write_bytes(base as *mut u8, value, size) };
        }

        let input = resource::test_buffer(65536);
        let (upload, upload_len) = resource::buffer_bytes(input).expect("input rows");
        crate::metal::memory::wrap(upload as usize, upload_len as usize);
        // SAFETY: this test owns the upload buffer, including the first BC block.
        unsafe { std::ptr::write_bytes(upload, 0x71, block_bytes) };

        let output = resource::test_buffer(65536);
        let (mapped, len) = resource::buffer_bytes(output).expect("output rows");
        crate::metal::memory::wrap(mapped as usize, len as usize);
        let footprint = PlacedFootprint {
            offset: 0,
            format,
            width: 12,
            height: 4,
            depth: 1,
            row_pitch: 256,
        };
        let mut recording = Recording::default();
        let dest_native = CopyTexture::resolve(dest, 0).expect("copy destination");
        if !dest_native.omitted {
            // The untrimmed baseline simulates an already initialized
            // surface. A newly materialized omitted mip must load itself.
            recording.fresh(&dest_native.texture);
        }
        assert!(recording.copy_region(
            &CopyLocation::whole(dest),
            [0; 3],
            &CopyLocation::whole(source),
            Some([0, 0, 0, 4, 4, 1]),
        ));
        assert!(recording.copy_region(
            &CopyLocation::whole(dest),
            [8, 0, 0],
            &CopyLocation::placed(input, footprint),
            Some([0, 0, 0, 4, 4, 1]),
        ));
        assert!(recording.copy_region(
            &CopyLocation::placed(output, footprint),
            [0; 3],
            &CopyLocation::whole(dest),
            Some([0, 0, 0, 12, 4, 1]),
        ));
        recording.close();
        let errors = m.errors();
        for segment in &recording.done {
            let serial = m
                .submit_words(segment.stream.words())
                .expect("copy commands");
            assert!(m.wait(serial, Duration::from_secs(5)) >= serial);
        }
        assert_eq!(m.errors(), errors);
        // SAFETY: the GPU has retired the writes into these three blocks.
        let bytes = unsafe { std::slice::from_raw_parts(mapped, 3 * block_bytes) };
        assert_eq!(bytes[..block_bytes], vec![0x96; block_bytes]);
        assert_eq!(bytes[block_bytes..2 * block_bytes], vec![0x28; block_bytes]);
        assert_eq!(bytes[2 * block_bytes..], vec![0x71; block_bytes]);
        crate::metal::memory::unwrap(upload as usize, 0);
        crate::metal::memory::unwrap(mapped as usize, 0);
        println!(
            "recorded {name} explicit texture copy preserved both blocks and the footprint upload"
        );
    }
}

/// `ResolveSubresource` names subresources as `level + slice * mips`; the
/// resolve must land in exactly that level and slice of the destination
/// (indices go through `CopyTexture::resolve`, as copies do).
#[test]
fn resolve_subresource_targets_the_indexed_level_and_slice() {
    use crate::metal::stream::Attachment;

    let m = crate::metal::metal().expect("the resolve fixture requires Metal");
    const RGBA8_UNORM: u32 = 28;
    const RENDER_TARGET: u32 = 1;
    const MIPS: u32 = 3;
    // Level 1, slice 1: swapping level and slice would name index 5.
    const DST_SUB: u32 = 1 + MIPS;
    let src = resource::test_texture_with(32, 32, RGBA8_UNORM, 0, 1, 1, 4, RENDER_TARGET);
    let dst = resource::test_texture_with(64, 64, RGBA8_UNORM, 0, MIPS as u16, 2, 1, RENDER_TARGET);
    let from = crate::metal::texture::texture(src).expect("multisampled source");
    let to = crate::metal::texture::texture(dst).expect("resolve destination");
    assert_eq!(from.samples, 4);

    let output = resource::test_buffer(65536);
    let (mapped, len) = resource::buffer_bytes(output).expect("output rows");
    crate::metal::memory::wrap(mapped as usize, len as usize);

    let mut recording = Recording::default();
    let clear = |texture, level, slice| Attachment { texture, level, slice, load: 1, store: 0 };
    let s = &mut recording.current.stream;
    // Black in the destination subresource, colour in the source.
    s.pass(&[(clear(to.handle, 1, 1), [0.0; 4])], None, None, (32, 32), 1, 1);
    s.end_pass();
    s.pass(&[(clear(from.handle, 0, 0), [0.25, 0.5, 0.75, 1.0])], None, None, (32, 32), 4, 1);
    s.end_pass();
    s.barrier();
    assert!(recording.resolve_subresource(dst, DST_SUB, src, 0, 0));
    let footprint = PlacedFootprint { offset: 0, format: RGBA8_UNORM, width: 32, height: 32, depth: 1, row_pitch: 256 };
    assert!(recording.copy_region(
        &CopyLocation::placed(output, footprint),
        [0; 3],
        &CopyLocation::subresource(dst, DST_SUB),
        None,
    ));
    recording.close();
    let errors = m.errors();
    for segment in &recording.done {
        let serial = m.submit_words(segment.stream.words()).expect("resolve commands");
        assert!(m.wait(serial, Duration::from_secs(5)) >= serial);
    }
    assert_eq!(m.errors(), errors);
    // SAFETY: the GPU has retired the writes into the read-back rows.
    let bytes = unsafe { std::slice::from_raw_parts(mapped, 256 * 32) };
    for (x, y) in [(0, 0), (31, 0), (0, 31), (31, 31)] {
        let px = &bytes[y * 256 + x * 4..][..4];
        assert!(
            px[0].abs_diff(64) <= 1 && px[1].abs_diff(128) <= 1 && px[2].abs_diff(191) <= 1 && px[3] == 255,
            "resolved texel ({x}, {y}) of level 1, slice 1: {px:?}"
        );
    }
    crate::metal::memory::unwrap(mapped as usize, 0);
    println!("resolved a 4x target into level 1, slice 1 of a {MIPS}-level, 2-slice destination");
}
