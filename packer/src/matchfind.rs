//! Match finder: for every position, list the candidate matches
//! (offset, maximal length) with strictly increasing length.

pub struct Matches {
    /// candidates[i] = list of (offset, maxlen), offsets increasing, lengths increasing
    pub candidates: Vec<Vec<(u32, u32)>>,
}

/// Length of the common run between `data[a..]` and `data[b..]` (a < b).
#[inline]
pub fn match_len(data: &[u8], a: usize, b: usize, limit: usize) -> usize {
    let mut l = 0;
    while l < limit && data[a + l] == data[b + l] {
        l += 1;
    }
    l
}

/// Find matches of length >= 2 with offsets in 1..=max_offset.
/// `depth` limits the number of chain steps per position.
pub fn find(data: &[u8], max_offset: usize, depth: usize) -> Matches {
    let n = data.len();
    let mut candidates: Vec<Vec<(u32, u32)>> = vec![Vec::new(); n];
    if n < 3 {
        // still allow tiny matches
    }
    let mut head = vec![usize::MAX; 65536];
    let mut prev = vec![usize::MAX; n];
    for i in 0..n {
        if i + 1 < n {
            let h = (data[i] as usize) | ((data[i + 1] as usize) << 8);
            // search
            let limit = n - i;
            let mut best = 1usize;
            let mut p = head[h];
            let mut steps = 0;
            while p != usize::MAX && steps < depth {
                let off = i - p;
                if off > max_offset {
                    break;
                }
                // quick reject
                if data[p + best.min(limit - 1)] == data[i + best.min(limit - 1)] {
                    let l = match_len(data, p, i, limit);
                    if l > best {
                        best = l;
                        candidates[i].push((off as u32, l as u32));
                        if l == limit {
                            break;
                        }
                    }
                }
                p = prev[p];
                steps += 1;
            }
            prev[i] = head[h];
            head[h] = i;
        }
    }
    Matches { candidates }
}
