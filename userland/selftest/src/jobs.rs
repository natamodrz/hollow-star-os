// Shared by `init` and its test child.

const SVC_TEST: &str = "svc.test";
const SVC_TEST_CHILD: &str = "svc.test.child";

/// Requests of the child.
const ASK_JOB: u64 = 1;
const READY: u64 = 2;

const OK: usize = 42;
const SHARED_BYTES: usize = 5 * 4096 + 1;

const JOB_EXIT: u64 = 0;
const JOB_READ_KERNEL: u64 = 1;
const JOB_READ_NULL: u64 = 2;
const JOB_WRITE_CONSTANT: u64 = 3;
const JOB_DISABLE_INTERRUPTS: u64 = 4;
const JOB_USE_PORT: u64 = 5;
const JOB_USE_FPU: u64 = 6;
const JOB_RUN_DATA: u64 = 7;
const JOB_BAD_POINTERS: u64 = 8;
const JOB_MEMORY: u64 = 9;
const JOB_WRITE_PROTECTED: u64 = 10;
const JOB_SHARE: u64 = 11;
const JOB_DIE_AS_SERVER: u64 = 12;
