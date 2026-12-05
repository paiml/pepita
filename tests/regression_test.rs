#![allow(clippy::borrow_as_ptr)]
//! Regression tests for Pepita kernel boundary and empty-input edge cases.

use pepita::blk_mq::{TagSetConfig, BLK_MQ_MAX_DEPTH, BLK_MQ_MAX_HW_QUEUES};
use pepita::constants::PAGE_SIZE;
use pepita::io_uring::IoUringCqe;
use pepita::memory::PhysAddr;
use pepita::simd::SimdOps;
use pepita::zram::{ZramConfig, ZramDevice};

#[test]
fn test_empty_input_handling() {
    // Unwritten zram pages read cleanly as all zeros.
    let device_bytes = u64::try_from(PAGE_SIZE * 4).expect("device size fits u64");
    let device = ZramDevice::new(ZramConfig::with_size(device_bytes)).expect("create zram device");
    let mut buf = [0xAAu8; PAGE_SIZE];
    device.read_page(0, &mut buf).expect("read unwritten page");
    assert_eq!(buf, [0u8; PAGE_SIZE]);

    // Undersized buffer must be rejected rather than panicking or reading short.
    let mut short = [0u8; 16];
    assert!(device.read_page(0, &mut short).is_err());

    // Empty slices must be handled cleanly by SIMD ops without panicking.
    let ops = SimdOps::new();
    let empty: [f32; 0] = [];
    let mut out: [f32; 0] = [];
    ops.vadd_f32(&empty, &empty, &mut out);
    assert!(out.is_empty());

    // Zero queues / zero depth must be rejected by TagSetConfig::validate.
    assert!(TagSetConfig::new(0, 128).validate().is_err());
    assert!(TagSetConfig::new(1, 0).validate().is_err());
}

#[test]
fn test_boundary_values() {
    // TagSetConfig exact boundary acceptance and max+1 rejection.
    assert!(TagSetConfig::new(1, 1).validate().is_ok());
    assert!(TagSetConfig::new(BLK_MQ_MAX_HW_QUEUES, BLK_MQ_MAX_DEPTH).validate().is_ok());
    assert!(TagSetConfig::new(BLK_MQ_MAX_HW_QUEUES + 1, 1).validate().is_err());
    assert!(TagSetConfig::new(1, BLK_MQ_MAX_DEPTH + 1).validate().is_err());

    // Out-of-bounds zram page index must return Err.
    let device_bytes = u64::try_from(PAGE_SIZE * 2).expect("device size fits u64");
    let device = ZramDevice::new(ZramConfig::with_size(device_bytes)).expect("create zram device");
    let mut buf = [0u8; PAGE_SIZE];
    assert!(device.read_page(2, &mut buf).is_err());
    assert!(device.write_page(2, &buf).is_err());

    // IoUringCqe boundary res values: 0 is success, -1 is error, i32::MAX is success.
    let cqe_zero = IoUringCqe::new(1, 0, 0);
    assert!(cqe_zero.is_success());
    assert_eq!(cqe_zero.result(), Some(0));

    let cqe_neg_one = IoUringCqe::new(2, -1, 0);
    assert!(cqe_neg_one.is_error());
    assert_eq!(cqe_neg_one.errno(), 1);

    let cqe_max = IoUringCqe::new(3, i32::MAX, 0);
    assert!(cqe_max.is_success());
    assert_eq!(cqe_max.result(), Some(u32::try_from(i32::MAX).expect("positive")));

    // PhysAddr page alignment boundaries.
    let page_size_u64 = u64::try_from(PAGE_SIZE).expect("PAGE_SIZE fits u64");
    let below = PhysAddr::new(page_size_u64 - 1);
    assert!(!below.is_page_aligned());
    assert_eq!(below.page_align_down().as_u64(), 0);
    let exact = PhysAddr::new(page_size_u64);
    assert!(exact.is_page_aligned());
    assert_eq!(exact.page_align_down().as_u64(), page_size_u64);
}
