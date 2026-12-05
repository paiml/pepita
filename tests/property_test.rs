#![allow(clippy::borrow_as_ptr)]
//! Property-based tests for Pepita kernel invariants.

use pepita::constants::PAGE_SIZE;
use pepita::memory::{Pfn, PhysAddr, VirtAddr};
use pepita::simd::SimdOps;
use pepita::zram::{ZramCompressor, ZramConfig, ZramDevice};

#[test]
fn test_roundtrip_invariant() {
    // Zram page write/read roundtrip across zero, same-fill, repetitive, and
    // incompressible patterns for both LZ4 and uncompressed modes.
    let device_bytes = u64::try_from(PAGE_SIZE * 16).expect("device size fits u64");
    for compressor in [ZramCompressor::Lz4, ZramCompressor::None] {
        let config = ZramConfig::with_size(device_bytes).compressor(compressor);
        let device = ZramDevice::new(config).expect("create zram device");

        let zero_page = [0u8; PAGE_SIZE];
        let same_page = [0xA5u8; PAGE_SIZE];
        let mut pattern_page = [0u8; PAGE_SIZE];
        let mut lcg_page = [0u8; PAGE_SIZE];
        let mut state: u32 = 0x1234_5678;
        for i in 0..PAGE_SIZE {
            pattern_page[i] = u8::try_from(i % 13).expect("mod 13 fits u8");
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            lcg_page[i] = u8::try_from(state >> 24).expect("top byte fits u8");
        }

        let cases: [&[u8; PAGE_SIZE]; 4] = [&zero_page, &same_page, &pattern_page, &lcg_page];
        for (idx, expected) in cases.iter().enumerate() {
            let page_idx = u64::try_from(idx).expect("index fits u64");
            device.write_page(page_idx, *expected).expect("write page");
            let mut actual = [0xFFu8; PAGE_SIZE];
            device.read_page(page_idx, &mut actual).expect("read page");
            assert_eq!(
                &actual, *expected,
                "zram roundtrip mismatch for compressor={compressor:?}, page={page_idx}"
            );
        }
    }

    // PhysAddr <-> Pfn roundtrip for page-aligned addresses.
    for pfn_val in [0u64, 1, 7, 1024, 0x000F_FFFF] {
        let pfn = Pfn::new(pfn_val);
        let phys = pfn.to_addr();
        assert!(phys.is_page_aligned(), "Pfn::to_addr must be page-aligned");
        assert_eq!(Pfn::from_addr(phys), pfn, "Pfn::from_addr must roundtrip Pfn");
    }
}

#[test]
fn test_associativity() {
    // SIMD vector addition associativity on real Pepita SimdOps.
    let ops = SimdOps::new();
    let a: Vec<f32> = (0u16..64).map(|i| f32::from(i) * 0.25).collect();
    let b: Vec<f32> = (0u16..64).map(|i| f32::from(64 - i) * 0.5).collect();
    let c: Vec<f32> = (0u16..64).map(|i| f32::from(i % 7)).collect();

    let mut ab = vec![0.0f32; 64];
    let mut ab_c = vec![0.0f32; 64];
    let mut bc = vec![0.0f32; 64];
    let mut a_bc = vec![0.0f32; 64];

    ops.vadd_f32(&a, &b, &mut ab);
    ops.vadd_f32(&ab, &c, &mut ab_c);
    ops.vadd_f32(&b, &c, &mut bc);
    ops.vadd_f32(&a, &bc, &mut a_bc);

    for i in 0..64 {
        assert!(
            (ab_c[i] - a_bc[i]).abs() < 1e-5,
            "vadd_f32 associativity violated at {i}: {} vs {}",
            ab_c[i],
            a_bc[i]
        );
    }

    // Address alignment idempotence: align_down(align_down(x)) == align_down(x).
    for raw in [0u64, 1, 4095, 4096, 4097, 0x1234_5678, 0xFFFF_8000_0000_1234] {
        let p = PhysAddr::new(raw);
        let pa = p.page_align_down();
        assert_eq!(pa.page_align_down(), pa, "PhysAddr::page_align_down must be idempotent");

        let v = VirtAddr::new(raw);
        let va = v.page_align_down();
        assert_eq!(va.page_align_down(), va, "VirtAddr::page_align_down must be idempotent");
    }
}
