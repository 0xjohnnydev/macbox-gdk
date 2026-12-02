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
