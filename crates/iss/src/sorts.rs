//! The engine's sort for a view's draws (0x19adf0): numbers of 64 bits, the smallest first, a quicksort down to the last pair. Each holds its draw's own number in its lowest bits, so no two are
//! alike, and whoever sorts them comes to the same order. The jobs that draw a view wait for it (0x1981b0). (`ISS_SORTS=0`: the engine's, to compare.)

host::for_game! {
    fn sort(n: i64, numbers: *mut u64, least: i32) {
        if n > least as i64 && !numbers.is_null() {
            let _s = sys::spans::span("a view's draws sorted", n as u64);
            // SAFETY: the engine's list of so many, which only this job works on.
            unsafe { std::slice::from_raw_parts_mut(numbers, n as usize) }.sort_unstable();
        }
    }
}
host::ours! {
    sort: 0x19adf0, fn(i64, *mut u64, i32), sort;
}
pub fn hooks() -> Vec<host::Replace> {
    if std::env::var("ISS_SORTS").is_ok_and(|v| v == "0") { vec![] } else { table() }
}
