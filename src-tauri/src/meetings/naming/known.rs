//! Which known person each voice of a meeting is. The rule and its two numbers are the ones of Anarlog (`crates/voiceprint/
//! src/matching.rs`, https://github.com/fastrepl/anarlog, MIT License, Copyright (c) Fastrepl), over the same kind of
//! embedding:
//!
//! - A person is as near to a voice as the nearest of the times that person was heard (`score`), not as an average of them.
//! - A voice takes a person's name only when each is the best of the other: the voice sounds like that person more than like
//!   any other, and that person sounds like this voice more than like any other of the meeting, both by `MIN_MARGIN`.
//! - So one person never names two voices, and a voice of somebody unknown keeps no name. In doubt there is no name.

/// How alike a voice and a known person must be (cosine similarity).
pub const MIN_SCORE: f32 = 0.62;
/// The best must beat the second best by this much, among the people and among the voices.
pub const MIN_MARGIN: f32 = 0.08;

pub fn normalized(embedding: &[f32]) -> Option<Vec<f32>> {
    let length = embedding.iter().map(|x| x * x).sum::<f32>().sqrt();
    (length > 1e-6 && embedding.iter().all(|x| x.is_finite())).then(|| embedding.iter().map(|x| x / length).collect())
}

fn cosine(a: &[f32], b: &[f32]) -> Option<f32> {
    (a.len() == b.len()).then(|| a.iter().zip(b).map(|(x, y)| x * y).sum())
}

/// How near a voice is to a person: the nearest of the person's samples. All of them are unit vectors.
fn score(voice: &[f32], samples: &[Vec<f32>]) -> Option<f32> {
    samples.iter().filter_map(|sample| cosine(voice, sample)).max_by(f32::total_cmp)
}

/// The position of the best score, if it is good enough and far enough from the second.
fn clear_best(scores: impl Iterator<Item = Option<f32>>) -> Option<usize> {
    let (mut best, mut second) = ((None, f32::NEG_INFINITY), f32::NEG_INFINITY);
    for (at, score) in scores.enumerate().filter_map(|(at, score)| Some((at, score?))) {
        if score > best.1 {
            second = best.1;
            best = (Some(at), score);
        } else {
            second = second.max(score);
        }
    }
    best.0.filter(|_| best.1 >= MIN_SCORE && best.1 - second >= MIN_MARGIN)
}

/// The person of each voice, by position: `voices` are unit vectors, and `people` the samples of each person.
pub fn pair(voices: &[Vec<f32>], people: &[Vec<Vec<f32>>]) -> Vec<Option<usize>> {
    let scores: Vec<Vec<Option<f32>>> = voices.iter().map(|voice| people.iter().map(|samples| score(voice, samples)).collect()).collect();
    scores
        .iter()
        .enumerate()
        .map(|(voice, row)| {
            let person = clear_best(row.iter().copied())?;
            (clear_best(scores.iter().map(|row| row[person])) == Some(voice)).then_some(person)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A unit vector whose cosine with the first axis is `likeness`; `axis` holds the rest.
    fn like(likeness: f32, axis: usize) -> Vec<f32> {
        let mut v = vec![0.0; 6];
        v[0] = likeness;
        v[axis] = (1.0 - likeness * likeness).sqrt();
        v
    }

    #[test]
    fn a_voice_takes_a_name_only_when_it_is_near_enough() {
        let person = vec![like(1.0, 1)];
        assert_eq!(pair(&[like(0.63, 1)], std::slice::from_ref(&person)), [Some(0)]);
        assert_eq!(pair(&[like(0.61, 1)], std::slice::from_ref(&person)), [None], "somebody unknown keeps no name");
        assert_eq!(pair(&[], &[person]), []);
        assert_eq!(pair(&[like(1.0, 1)], &[]), [None]);
    }

    #[test]
    fn a_voice_between_two_people_and_a_person_between_two_voices_get_no_name() {
        // The voice is at 0.80 of one person and 0.75 of the other.
        assert_eq!(pair(&[like(1.0, 1)], &[vec![like(0.80, 1)], vec![like(0.75, 2)]]), [None]);
        assert_eq!(pair(&[like(1.0, 1)], &[vec![like(0.85, 1)], vec![like(0.75, 2)]]), [Some(0)]);
        // The same from the other side.
        assert_eq!(pair(&[like(0.80, 1), like(0.75, 2)], &[vec![like(1.0, 1)]]), [None, None]);
        assert_eq!(pair(&[like(0.75, 1), like(0.85, 2)], &[vec![like(1.0, 1)]]), [None, Some(0)], "one person names one voice");
    }

    #[test]
    fn a_person_is_known_by_the_nearest_time_they_were_heard() {
        let far = like(0.0, 2);
        assert_eq!(pair(&[like(1.0, 1)], &[vec![far.clone(), like(0.9, 1)]]), [Some(0)]);
        assert_eq!(pair(&[vec![1.0; 3]], &[vec![far]]), [None], "numbers of another length are never compared");
    }
}
