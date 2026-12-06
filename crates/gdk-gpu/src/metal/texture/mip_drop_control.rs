use super::*;
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree,
};

#[test]
fn retained_bc_mips_match_full_chain_bytes() {
    check_chain(71, "BC1", 8);
    check_chain(98, "BC7", 16);
}

fn check_chain(format: u32, name: &str, block_bytes: u64) {
    let Some(m) = super::super::metal() else {
        panic!("this control requires the Metal bridge");
    };
    let resource = crate::resource::test_texture(512, 512, format, 0);
    let (_, mut desc) = crate::resource::texture_memory(resource).expect("BC description");
    desc.mip_levels = 10;
    let layout = crate::resource::texture_layout(&desc)
        .expect("BC layout")
        .planes[0]
        .layout
        .clone();
    let len = (layout.size as usize).next_multiple_of(1 << 16);
    // SAFETY: fresh CPU backing for the fixture.
    let mem = unsafe {
        VirtualAlloc(
            std::ptr::null(),
            len,
            MEM_RESERVE | MEM_COMMIT,
            PAGE_READWRITE,
        )
    }
    .cast::<u8>();
    assert!(!mem.is_null());
    // SAFETY: mem owns len bytes through completion of this test.
    let raw = unsafe { std::slice::from_raw_parts_mut(mem, len) };
    for (i, byte) in raw.iter_mut().enumerate() {
        *byte = ((i.wrapping_mul(37) ^ (i >> 5)) | 1) as u8;
    }

    let tex = make(mem as usize, &desc, 0).expect("sampled texture");
    let base = mip_drop::configured();
    assert_eq!(tex.host_mip_base, base);
    let coarsest = desc.mip_levels as u32 - 1;
    let mut stream = Stream::default();
    let staging = tex.refresh(1, &mut stream).expect("initial BC upload");
    let leading = (base != 0).then(|| {
        tex.omitted_copy_backing(&desc)
            .expect("omitted copy backing")
    });
    let leading_staging = leading.as_ref().map(|texture| {
        texture
            .refresh_now(1, &mut stream)
            .expect("initial copy backing upload")
    });
    let readback = m.new_buffer(1 << 20).expect("readback buffer");
    let mut expected = Vec::new();
    let mut cursor = 0u64;
    stream.barrier();
    for logical in 0..=coarsest {
        let dim = 512u32 >> logical;
        let blocks = dim.div_ceil(4);
        let row = u64::from(blocks) * block_bytes;
        let pitch = row.next_multiple_of(256);
        let bytes = (pitch * u64::from(blocks)) as usize;
        let mut mip_bytes = vec![0u8; bytes];
        layout
            .detile(raw, logical, 0, &mut mip_bytes, pitch as usize, bytes)
            .expect("reference mip");
        let (handle, level) = tex.host_mip(logical).map_or_else(
            || {
                (
                    leading.as_ref().expect("leading mip backing").handle,
                    logical,
                )
            },
            |level| (tex.handle, level),
        );
        stream.download(
            handle,
            level,
            0,
            [0; 3],
            [dim, dim, 1],
            readback.handle,
            cursor,
            pitch,
            bytes as u64,
        );
        expected.push((
            logical,
            cursor as usize,
            row as usize,
            pitch as usize,
            blocks as usize,
            mip_bytes,
        ));
        cursor += bytes as u64;
    }
    assert!(cursor <= 1 << 20);
    let errors = m.errors();
    let serial = m
        .submit(&mut stream)
        .expect("ordered mip upload and readback");
    assert!(m.wait(serial, std::time::Duration::from_secs(5)) >= serial);
    assert_eq!(m.errors(), errors);
    // SAFETY: the GPU has retired the writes into this shared readback buffer.
    let actual = unsafe { std::slice::from_raw_parts(readback.cpu as *const u8, cursor as usize) };
    for (logical, offset, row, pitch, rows, expected) in expected {
        for y in 0..rows {
            let at = y * pitch;
            assert_eq!(
                &actual[offset + at..offset + at + row],
                &expected[at..at + row],
                "{name} retained mip {logical}, row {y}"
            );
        }
    }
    let full_view = tex
        .view((tex.format, tex.kind, 0, tex.mips, 0, 1, 0))
        .expect("full view");
    assert_eq!(full_view.resource_id, tex.resource_id);
    if let Some(leading) = leading {
        assert!(Arc::ptr_eq(
            &leading,
            &tex.omitted_copy_backing(&desc).unwrap()
        ));
        let block = block_bytes as usize;
        let adjacent = actual[block..2 * block].to_vec();
        let replacement = m.new_buffer(4096).expect("replacement block");
        // SAFETY: replacement has at least block_bytes writable bytes and is
        // retained through the copy's completion.
        unsafe {
            std::ptr::write_bytes(replacement.cpu as *mut u8, 0x96, block_bytes as usize);
        }
        let mut copy = Stream::default();
        copy.upload(
            replacement.handle,
            0,
            256,
            256,
            leading.handle,
            0,
            0,
            [0; 3],
            [4, 4, 1],
        );
        leading.gpu_wrote();
        assert!(leading.refresh_now(2, &mut copy).is_none());
        copy.barrier();
        copy.download(
            leading.handle,
            0,
            0,
            [0; 3],
            [8, 4, 1],
            readback.handle,
            0,
            256,
            256,
        );
        let serial = m
            .submit(&mut copy)
            .expect("copy then read back the replaced block");
        assert!(m.wait(serial, std::time::Duration::from_secs(5)) >= serial);
        assert_eq!(m.errors(), errors);
        // SAFETY: the GPU has retired the writes into the buffer.
        let changed = unsafe { std::slice::from_raw_parts(readback.cpu as *const u8, 2 * block) };
        assert!(changed[..block].iter().all(|&byte| byte == 0x96));
        assert_eq!(&changed[block..], adjacent);
        m.release(replacement.handle);
        drop(leading_staging);
    }
    m.release(readback.handle);
    drop(staging);
    drop(tex);
    // SAFETY: guest backing is ours and all GPU work above has finished.
    unsafe { VirtualFree(mem.cast(), 0, MEM_RELEASE) };
    println!(
        "compared every {name} mip with host mip base {base}, including explicit copies of omitted levels"
    );
}
