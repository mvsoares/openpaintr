//! Loops over the rows of an image that may run on several threads. Each row is
//! computed on its own, so results do not depend on the number of threads.

/// Buffers shorter than this are filled on the calling thread, where waking
/// others would cost more than it saves.
#[cfg(feature = "parallel")]
const MIN_PARALLEL_LEN: usize = 1 << 15;

/// Calls `row` with the index and contents of every `width`-long row of `data`.
pub fn for_each_row<T: Send>(data: &mut [T], width: usize, row: impl Fn(usize, &mut [T]) + Sync) {
    for_each_row_with(
        data,
        width,
        || (),
        |(), index, contents| row(index, contents),
    );
}

/// [`for_each_row`] with scratch space from `scratch`, which each thread
/// creates and reuses from row to row.
pub fn for_each_row_with<T: Send, S>(
    data: &mut [T],
    width: usize,
    scratch: impl Fn() -> S + Sync + Send,
    row: impl Fn(&mut S, usize, &mut [T]) + Sync,
) {
    if width == 0 {
        return;
    }
    #[cfg(feature = "parallel")]
    if data.len() >= MIN_PARALLEL_LEN {
        use rayon::prelude::*;
        data.par_chunks_mut(width).enumerate().for_each_init(
            &scratch,
            |state, (index, contents)| {
                row(state, index, contents);
            },
        );
        return;
    }
    let mut state = scratch();
    for (index, contents) in data.chunks_mut(width).enumerate() {
        row(&mut state, index, contents);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_row_is_visited_once_whatever_the_size() {
        for len in [0, 1, 700, 100_000] {
            let mut data = vec![0_usize; len];
            for_each_row(&mut data, 7, |index, row| {
                for value in row {
                    *value += index + 1;
                }
            });
            assert!(
                data.iter()
                    .enumerate()
                    .all(|(at, &value)| value == at / 7 + 1)
            );
        }
    }
}
