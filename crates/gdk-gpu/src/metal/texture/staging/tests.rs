use super::{CHUNK_BYTES, CHUNK_MIB, DEFAULT_IDLE_CHUNKS, RawChunk, cache_chunk, idle_chunk_limit};

#[test]
fn idle_budget_preserves_default_and_never_rounds_up() {
    assert_eq!(idle_chunk_limit(None) * CHUNK_MIB, 256);
    assert_eq!(idle_chunk_limit(Some("invalid")), DEFAULT_IDLE_CHUNKS);
    assert_eq!(idle_chunk_limit(Some("0")), 0);
    assert_eq!(idle_chunk_limit(Some("7")), 0);
    assert_eq!(idle_chunk_limit(Some("16")), 2);
    assert_eq!(idle_chunk_limit(Some("23")), 2);
    assert_eq!(idle_chunk_limit(Some("128")), 16);
    assert_eq!(idle_chunk_limit(Some("256")), DEFAULT_IDLE_CHUNKS);
    assert_eq!(idle_chunk_limit(Some("512")), DEFAULT_IDLE_CHUNKS);
}

#[test]
fn two_chunk_budget_reuses_retired_chunks_and_rejects_overflow() {
    let chunk = |handle, len| RawChunk {
        at: std::ptr::null_mut(),
        len,
        handle,
        virtual_alloc: false,
    };
    let limit = idle_chunk_limit(Some("16"));
    let mut pool = Vec::new();
    assert!(cache_chunk(&mut pool, limit, chunk(1, CHUNK_BYTES)).is_none());
    assert!(cache_chunk(&mut pool, limit, chunk(2, CHUNK_BYTES)).is_none());
    assert_eq!(
        cache_chunk(&mut pool, limit, chunk(3, CHUNK_BYTES))
            .unwrap()
            .handle,
        3
    );
    assert_eq!(pool.pop().unwrap().handle, 2);
    assert_eq!(
        cache_chunk(&mut pool, limit, chunk(4, 2 * CHUNK_BYTES))
            .unwrap()
            .handle,
        4
    );
    assert!(cache_chunk(&mut pool, limit, chunk(3, CHUNK_BYTES)).is_none());
    assert_eq!(pool.pop().unwrap().handle, 3);
    assert_eq!(pool.pop().unwrap().handle, 1);
    assert_eq!(
        cache_chunk(&mut pool, 0, chunk(5, CHUNK_BYTES))
            .unwrap()
            .handle,
        5
    );
    assert!(pool.is_empty());
}
