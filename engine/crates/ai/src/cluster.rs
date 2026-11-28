//! Average-link agglomerative clustering of vectors by their cosine (§3.12 of the video AI spec):
//! the voice prints of a transcript's windows into speakers (§12.2), the faces of tracks into
//! people (§13.2).
//!
//! Every vector is first made of length 1, so that the dot product of two is their cosine. The
//! similarity of two clusters is the mean cosine of a member of the one and a member of the other
//! (average link). Clusters are merged, the most similar pair first, until the most similar pair
//! left is less similar than a threshold, or until as many clusters are left as were asked for.
//!
//! The merges are found by the chain of nearest neighbours: a cluster's nearest, then that one's
//! nearest, until two clusters are each other's nearest, which are merged. For average link this
//! finds the merges that merging the most similar pair first finds, in a time and a memory that
//! grow as the square of the vectors (a similarity of four bytes for each pair: 46 MB for 4800
//! vectors).

/// The cosine of `a` and `b`: their dot product over the product of their lengths, both taken
/// over the length of the shorter; 0 where either is of length 0 or not finite.
#[must_use]
pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    let (mut dot, mut squares_a, mut squares_b) = (0.0_f64, 0.0_f64, 0.0_f64);
    for (&x, &y) in a.iter().zip(b) {
        let (x, y) = (f64::from(x), f64::from(y));
        dot += x * y;
        squares_a += x * x;
        squares_b += y * y;
    }
    let lengths = (squares_a * squares_b).sqrt();
    if lengths > 0.0 && lengths.is_finite() {
        (dot / lengths).clamp(-1.0, 1.0) as f32
    } else {
        0.0
    }
}

/// `vector` made of length 1; zeros where its length is 0 or not finite.
#[must_use]
pub fn normalised(vector: &[f32]) -> Vec<f32> {
    let length = vector
        .iter()
        .map(|&x| f64::from(x) * f64::from(x))
        .sum::<f64>()
        .sqrt();
    if length > 0.0 && length.is_finite() {
        vector
            .iter()
            .map(|&x| (f64::from(x) / length) as f32)
            .collect()
    } else {
        vec![0.0; vector.len()]
    }
}

/// The mean of `vectors` as they are given (the longest giving the length, a shorter one
/// counting as zeros beyond its end), made of length 1: the direction that they share. Empty
/// where no vector is given.
#[must_use]
pub fn centroid(vectors: &[&[f32]]) -> Vec<f32> {
    let length = vectors
        .iter()
        .fold(0, |longest, vector| longest.max(vector.len()));
    let mut sums = vec![0.0_f64; length];
    for vector in vectors {
        for (sum, &x) in sums.iter_mut().zip(vector.iter()) {
            *sum += f64::from(x);
        }
    }
    let count = vectors.len().max(1) as f64;
    let mean: Vec<f32> = sums.iter().map(|&sum| (sum / count) as f32).collect();
    normalised(&mean)
}

/// A cluster for each of `vectors`, by average-link agglomerative clustering of their cosines.
///
/// Clusters are merged, the most similar pair first, while that pair's similarity is at least
/// `threshold`; or, where `count` is given, until `count` clusters are left (at least 1), however
/// similar they are, `threshold` then not looked at. The clusters are numbered from 0 in the
/// order of their first members: the first vector is of cluster 0, the first vector that is not
/// of cluster 1, and so on.
#[must_use]
pub fn agglomerate(vectors: &[Vec<f32>], threshold: f32, count: Option<usize>) -> Vec<usize> {
    let units: Vec<Vec<f32>> = vectors.iter().map(|vector| normalised(vector)).collect();
    let merges = merges_of(&units);
    let taken = match count {
        Some(count) => units.len().saturating_sub(count.max(1)),
        None => merges
            .iter()
            .take_while(|merge| merge.similarity >= threshold)
            .count(),
    };
    let mut parents: Vec<usize> = (0..units.len()).collect();
    for merge in merges.iter().take(taken) {
        join(&mut parents, merge.kept, merge.gone);
    }
    numbered(&mut parents)
}

/// Two clusters merged: the one kept (which holds the lower first member) and the one gone into
/// it, and how similar the two were.
#[derive(Clone, Copy, Debug)]
struct Merge {
    similarity: f32,
    kept: usize,
    gone: usize,
}

/// The merges of the average-link clustering of `units` (vectors of length 1), the most similar
/// first: one fewer than the units.
fn merges_of(units: &[Vec<f32>]) -> Vec<Merge> {
    let total = units.len();
    let mut pairs = Pairs::of(units);
    let mut sizes = vec![1_usize; total];
    let mut active = vec![true; total];
    let mut chain: Vec<usize> = Vec::new();
    let mut merges = Vec::with_capacity(total.saturating_sub(1));
    while merges.len() + 1 < total {
        if chain.is_empty() {
            let Some(first) = active.iter().position(|&on| on) else {
                break;
            };
            chain.push(first);
        }
        let Some((a, b)) = reciprocal(&pairs, &active, &mut chain) else {
            break;
        };
        let (kept, gone) = (a.min(b), a.max(b));
        let similarity = pairs.get(kept, gone);
        let (size_kept, size_gone) = (sizes[kept] as f64, sizes[gone] as f64);
        for (other, &on) in active.iter().enumerate() {
            if on && other != kept && other != gone {
                let mixed = (size_kept * f64::from(pairs.get(kept, other))
                    + size_gone * f64::from(pairs.get(gone, other)))
                    / (size_kept + size_gone);
                pairs.set(kept, other, mixed as f32);
            }
        }
        sizes[kept] += sizes[gone];
        active[gone] = false;
        merges.push(Merge {
            similarity,
            kept,
            gone,
        });
    }
    // Stable: merges as similar as each other stay in the order found, each after the merges
    // that made its clusters.
    merges.sort_by(|a, b| b.similarity.total_cmp(&a.similarity));
    merges
}

/// Grows `chain` by nearest neighbours until its last two clusters are each other's nearest,
/// and takes those two off it.
fn reciprocal(pairs: &Pairs, active: &[bool], chain: &mut Vec<usize>) -> Option<(usize, usize)> {
    loop {
        let &last = chain.last()?;
        let before = chain.len().checked_sub(2).map(|index| chain[index]);
        let nearest = nearest(pairs, active, last, before)?;
        if Some(nearest) == before {
            chain.truncate(chain.len() - 2);
            return Some((last, nearest));
        }
        chain.push(nearest);
    }
}

/// The active cluster most similar to `of` (but `of` itself); `before` wherever it is as similar
/// as the most similar, so that a chain never turns back on itself.
fn nearest(pairs: &Pairs, active: &[bool], of: usize, before: Option<usize>) -> Option<usize> {
    let mut best = before.map(|other| (other, pairs.get(of, other)));
    for (other, _) in active
        .iter()
        .enumerate()
        .filter(|&(other, &on)| on && other != of)
    {
        let similarity = pairs.get(of, other);
        if best.is_none_or(|(_, most)| similarity > most) {
            best = Some((other, similarity));
        }
    }
    best.map(|(other, _)| other)
}

/// The similarity of every two clusters, by the first members that name them: the triangle
/// above the diagonal, row by row.
struct Pairs {
    count: usize,
    values: Vec<f32>,
}

impl Pairs {
    /// The cosines of every two of `units`.
    fn of(units: &[Vec<f32>]) -> Pairs {
        let count = units.len();
        let mut values = Vec::with_capacity(count * count.saturating_sub(1) / 2);
        for (index, a) in units.iter().enumerate() {
            for b in &units[index + 1..] {
                values.push(dot(a, b));
            }
        }
        Pairs { count, values }
    }

    /// The place of the pair of `a` and `b` (two different clusters).
    fn at(&self, a: usize, b: usize) -> usize {
        let (row, column) = if a < b { (a, b) } else { (b, a) };
        row * self.count - row * (row + 1) / 2 + column - row - 1
    }

    fn get(&self, a: usize, b: usize) -> f32 {
        self.values[self.at(a, b)]
    }

    fn set(&mut self, a: usize, b: usize, similarity: f32) {
        let at = self.at(a, b);
        self.values[at] = similarity;
    }
}

/// The dot product of `a` and `b`, over the length of the shorter.
fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter()
        .zip(b)
        .map(|(&x, &y)| f64::from(x) * f64::from(y))
        .sum::<f64>() as f32
}

/// The root of `item`'s set in `parents`, the path on the way made shorter.
fn root(parents: &mut [usize], item: usize) -> usize {
    let mut item = item;
    while parents[item] != item {
        parents[item] = parents[parents[item]];
        item = parents[item];
    }
    item
}

/// The sets of `a` and `b` made one, under the lower of their roots.
fn join(parents: &mut [usize], a: usize, b: usize) {
    let (a, b) = (root(parents, a), root(parents, b));
    if a != b {
        parents[a.max(b)] = a.min(b);
    }
}

/// The number of each item's set: the sets numbered from 0 in the order of their first items.
fn numbered(parents: &mut [usize]) -> Vec<usize> {
    let mut numbers: Vec<Option<usize>> = vec![None; parents.len()];
    let mut next = 0;
    let mut clusters = Vec::with_capacity(parents.len());
    for item in 0..parents.len() {
        let top = root(parents, item);
        let number = *numbers[top].get_or_insert(next);
        if number == next {
            next += 1;
        }
        clusters.push(number);
    }
    clusters
}

#[cfg(test)]
mod tests {
    use super::*;

    // -----------------------------------------------------------------------------------------
    // The bounds of this file. Those marked GUESS were written without the tests having run.
    // -----------------------------------------------------------------------------------------

    /// How far a centroid's values may be from those worked out by hand. GUESS.
    const CLOSE: f32 = 1e-6;

    /// How much less similar the next merge of the plain clustering must be than the one before
    /// for a cut between them to be checked: the chain's similarities are kept in `f32`, the
    /// plain ones worked out in `f64`, and a cut nearer to either than this could fall on its
    /// other side by rounding alone. Not a bound of a result: a margin chosen to leave out
    /// near ties.
    const SURE: f64 = 1e-4;

    /// The least number of the 22 cuts between the 23 merges of 24 scattered vectors that are
    /// far enough from a tie to be checked (merges within a group are some hundredths apart).
    /// GUESS.
    const LEAST_CHECKED: usize = 12;

    /// A vector of length 1 at `degrees` in the plane.
    fn at_angle(degrees: f32) -> Vec<f32> {
        let radians = degrees.to_radians();
        vec![radians.cos(), radians.sin()]
    }

    /// Two groups, near the first axis and near the second, their members interleaved.
    fn two_groups() -> Vec<Vec<f32>> {
        vec![
            vec![1.0, 0.1, 0.0],
            vec![0.0, 1.0, 0.1],
            vec![0.9, 0.0, 0.1],
            vec![0.1, 0.9, 0.0],
            vec![1.0, 0.0, 0.0],
        ]
    }

    /// `count` vectors of `size` numbers in three groups about three directions, with noise, the
    /// members of the groups interleaved; the same at every run.
    fn scattered(count: usize, size: usize) -> Vec<Vec<f32>> {
        let mut state = 0x1234_5678_u32;
        let mut next = move || {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 8) as f32 / 16_777_216.0 - 0.5
        };
        let centres: Vec<Vec<f32>> = (0..3)
            .map(|_| (0..size).map(|_| next()).collect())
            .collect();
        (0..count)
            .map(|index| {
                centres[index % 3]
                    .iter()
                    .map(|&x| x + 0.4 * next())
                    .collect()
            })
            .collect()
    }

    /// The mean cosine of the vectors of `first` and of `second` (indices into `units`).
    fn mean_cosine(units: &[Vec<f32>], first: &[usize], second: &[usize]) -> f64 {
        let mut sum = 0.0;
        for &a in first {
            for &b in second {
                sum += f64::from(cosine(&units[a], &units[b]));
            }
        }
        sum / (first.len() * second.len()) as f64
    }

    /// The plain average-link clustering of `vectors`, for a check of the chain of nearest
    /// neighbours: the pair of clusters whose members' mean cosine is the highest merged first,
    /// again and again until one is left. For each merge, its similarity and the clusters after
    /// it, numbered by their first members.
    fn plainly(vectors: &[Vec<f32>]) -> Vec<(f64, Vec<usize>)> {
        let units: Vec<Vec<f32>> = vectors.iter().map(|vector| normalised(vector)).collect();
        // Kept in the order of their first members: a cluster merged into one before it leaves
        // that order as it was.
        let mut clusters: Vec<Vec<usize>> = (0..units.len()).map(|index| vec![index]).collect();
        let mut steps = Vec::new();
        while clusters.len() > 1 {
            let mut best = (f64::NEG_INFINITY, 0, 1);
            for (a, first) in clusters.iter().enumerate() {
                for (b, second) in clusters.iter().enumerate().skip(a + 1) {
                    let similarity = mean_cosine(&units, first, second);
                    if similarity > best.0 {
                        best = (similarity, a, b);
                    }
                }
            }
            let (similarity, kept, gone) = best;
            let members = clusters.remove(gone);
            clusters[kept].extend(members);
            let mut numbers = vec![0; units.len()];
            for (number, members) in clusters.iter().enumerate() {
                for &member in members {
                    numbers[member] = number;
                }
            }
            steps.push((similarity, numbers));
        }
        steps
    }

    #[test]
    fn the_chain_of_nearest_neighbours_cuts_where_the_most_similar_pair_first_cuts() {
        let vectors = scattered(24, 8);
        let steps = plainly(&vectors);
        assert_eq!(steps.len(), vectors.len() - 1);
        let mut checked = 0;
        for (index, pair) in steps.windows(2).enumerate() {
            let ((similarity, clusters), (next, _)) = (&pair[0], &pair[1]);
            if similarity - next < SURE {
                continue;
            }
            let threshold = f64::midpoint(*similarity, *next) as f32;
            assert_eq!(
                &agglomerate(&vectors, threshold, None),
                clusters,
                "cut at {threshold}, after merge {index}"
            );
            let left = vectors.len() - index - 1;
            assert_eq!(
                &agglomerate(&vectors, 2.0, Some(left)),
                clusters,
                "{left} clusters asked for"
            );
            checked += 1;
        }
        // Most cuts are far from a tie: the check is not left empty by the margin.
        assert!(checked >= LEAST_CHECKED, "{checked} cuts checked");
    }

    #[test]
    fn two_groups_apart_are_two_clusters_numbered_by_their_first_members() {
        let vectors = two_groups();
        assert_eq!(agglomerate(&vectors, 0.5, None), [0, 1, 0, 1, 0]);
        assert_eq!(agglomerate(&vectors, 1.5, None), [0, 1, 2, 3, 4]);
        assert_eq!(agglomerate(&vectors, -1.5, None), [0, 0, 0, 0, 0]);
    }

    #[test]
    fn a_count_asked_for_is_the_count_of_clusters_whatever_the_threshold() {
        let vectors = two_groups();
        assert_eq!(agglomerate(&vectors, 1.5, Some(1)), [0, 0, 0, 0, 0]);
        assert_eq!(agglomerate(&vectors, 1.5, Some(2)), [0, 1, 0, 1, 0]);
        assert_eq!(agglomerate(&vectors, -1.5, Some(5)), [0, 1, 2, 3, 4]);
        assert_eq!(agglomerate(&vectors, 0.5, Some(9)), [0, 1, 2, 3, 4]);
        assert_eq!(agglomerate(&vectors, 0.5, Some(0)), [0, 0, 0, 0, 0]);
    }

    #[test]
    fn average_link_does_not_chain_neighbours_into_one_cluster() {
        // 0° and 30° are as similar as 65° and 95° (cos 30° ≈ 0.87), 30° and 65° nearly so
        // (cos 35° ≈ 0.82): a single link would make one cluster of all four at 0.8, the
        // average link of the two pairs is about 0.39.
        let vectors: Vec<Vec<f32>> = [0.0, 30.0, 65.0, 95.0].into_iter().map(at_angle).collect();
        assert_eq!(agglomerate(&vectors, 0.8, None), [0, 0, 1, 1]);
        assert_eq!(agglomerate(&vectors, 0.3, None), [0, 0, 0, 0]);
    }

    #[test]
    fn nothing_to_cluster_gives_nothing_and_one_vector_one_cluster() {
        assert_eq!(agglomerate(&[], 0.5, None), [] as [usize; 0]);
        assert_eq!(agglomerate(&[vec![0.0, 0.0]], 0.5, Some(3)), [0]);
        assert_eq!(agglomerate(&[vec![1.0], vec![2.0]], 0.5, None), [0, 0]);
    }

    #[test]
    fn the_cosine_is_of_the_directions_alone() {
        assert_eq!(cosine(&[1.0, 0.0], &[0.0, 1.0]), 0.0);
        assert_eq!(cosine(&[1.0, 2.0], &[2.0, 4.0]), 1.0);
        assert_eq!(cosine(&[1.0, 0.0], &[-3.0, 0.0]), -1.0);
        assert_eq!(cosine(&[0.0, 0.0], &[1.0, 1.0]), 0.0);
        assert_eq!(cosine(&[], &[]), 0.0);
    }

    #[test]
    fn a_centroid_is_the_mean_made_of_length_one() {
        let (a, b) = ([1.0_f32, 0.0], [0.0_f32, 1.0]);
        let mean = centroid(&[&a[..], &b[..]]);
        assert_eq!(mean.len(), 2);
        for value in &mean {
            assert!(
                (value - std::f32::consts::FRAC_1_SQRT_2).abs() < CLOSE,
                "{value}"
            );
        }
        let one = [3.0_f32, 4.0];
        let single = centroid(&[&one[..]]);
        assert!((single[0] - 0.6).abs() < CLOSE && (single[1] - 0.8).abs() < CLOSE);
        assert_eq!(centroid(&[]), Vec::<f32>::new());
        assert_eq!(normalised(&[0.0, 0.0]), [0.0, 0.0]);
    }
}
