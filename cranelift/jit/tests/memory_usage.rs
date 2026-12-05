use cranelift_jit::{BranchProtection, JITMemoryKind, JITMemoryProvider, SystemMemoryProvider};

#[test]
fn mapped_storage_tracks_pages_and_release() {
    let before = SystemMemoryProvider::mapped_bytes();
    let page = region::page::size();
    let mut provider = SystemMemoryProvider::new();
    provider.allocate(1, 1, JITMemoryKind::Executable).unwrap();
    assert_eq!(SystemMemoryProvider::mapped_bytes(), before + page);
    provider.allocate(1, 1, JITMemoryKind::Executable).unwrap();
    assert_eq!(SystemMemoryProvider::mapped_bytes(), before + page);
    provider.allocate(1, 1, JITMemoryKind::ReadOnly).unwrap();
    assert_eq!(SystemMemoryProvider::mapped_bytes(), before + page * 2);
    provider.finalize(BranchProtection::None).unwrap();
    // SAFETY: no pointer escapes the test and no generated code is executing.
    unsafe { provider.free_memory() };
    assert_eq!(SystemMemoryProvider::mapped_bytes(), before);
    provider.allocate(1, 1, JITMemoryKind::Writable).unwrap();
    assert_eq!(SystemMemoryProvider::mapped_bytes(), before + page);
    drop(provider);
    assert_eq!(SystemMemoryProvider::mapped_bytes(), before);
}
