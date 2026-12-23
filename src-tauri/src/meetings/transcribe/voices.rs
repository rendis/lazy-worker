//! The voices of the meeting channel ("Otros"). The helper separates the voices inside one chunk and measures how each
//! sounds (a speaker embedding). This book gives each sound a name that holds for the whole meeting: a voice that
//! sounds like one already heard is that voice, and a new sound is a new voice (`v1`, `v2`, ...).
//!
//! The method is the one that pyannote publishes for `pyannote/speaker-diarization-3.1` (its `config.yaml`, clustering
//! block), with the embedding model of that pipeline (WeSpeaker ResNet34 VoxCeleb LM, whose ONNX sherpa-onnx ships):
//! - Embeddings are unit vectors. Clusters are joined by **centroid linkage** on the Euclidean distance, cut at
//!   **`THRESHOLD` = 0.7045654963945799** (`AgglomerativeClustering`: `linkage(method="centroid")`, then
//!   `fcluster(criterion="distance")`).
//! - A cluster with fewer than `MIN_CLUSTER_SIZE` = 12 embeddings (at most a tenth of all, at least one) is small, and
//!   joins the nearest large cluster by the cosine distance of the centroids.
//!
//! Live, a sound joins the nearest voice when it is inside the threshold, and a voice is merged into an older one when
//! their centroids come inside it (the same cut, one step at a time). When the recording ends, `Book::finish` runs the
//! complete method over every embedding of the meeting, so the final labels do not depend on the order of the chunks.
//! The embeddings are the voiceprints that the vault keeps for naming people later; they never leave the device.
//!
//! Sources (read for this code): the `config.yaml` of `pyannote/speaker-diarization-3.1` (embedding
//! `pyannote/wespeaker-voxceleb-resnet34-LM`, clustering `centroid`, `min_cluster_size` 12, `threshold`
//! 0.7045654963945799), and `pyannote/audio/pipelines/clustering.py` (`AgglomerativeClustering`). sherpa-onnx's own
//! `FastClustering` is complete linkage on the cosine distance, a different cut, so it is not used across chunks.

/// pyannote's `threshold` for `speaker-diarization-3.1`: the Euclidean distance between unit vectors where centroid
/// linkage stops joining. As a cosine similarity it is `1 - threshold^2 / 2`, about 0.752.
pub const THRESHOLD: f32 = 0.704_565_5;
/// pyannote's `min_cluster_size`.
pub const MIN_CLUSTER_SIZE: usize = 12;
/// The most voices one meeting has. A voice over this joins the nearest one.
pub const MAX_VOICES: usize = 24;
/// A sound with less speech than this does not make a voice (the live counterpart of `MIN_CLUSTER_SIZE`: a short
/// stretch measures too little of a voice). It joins the nearest voice without changing it. The first voice of a
/// meeting is made from any sound, because the book must start.
pub const ENROLL_MS: u64 = 2_000;
/// The most observations the final pass clusters. More are averaged first (neighbors of one voice), so the pass stays
/// fast on a long meeting.
const MAX_OBSERVATIONS: usize = 400;
/// A speaker embedding is kept for the final pass at most this many times.
const MAX_KEPT: usize = 8_000;

pub struct Voice {
    pub id: String,
    /// The average embedding, with length 1: the voiceprint.
    pub centroid: Vec<f32>,
    /// The mean of the embeddings (not scaled), which is what centroid linkage measures.
    mean: Vec<f32>,
    count: f32,
    /// How long this voice has spoken, in milliseconds, as far as it counts.
    speech: f32,
    /// The voice that this one was merged into.
    into: Option<usize>,
}

impl Voice {
    /// How long this voice has spoken, as far as it counts (about, in milliseconds).
    pub fn speech_ms(&self) -> u64 {
        self.speech as u64
    }
}

/// One measured sound of the meeting, kept for the final pass.
#[derive(Clone)]
struct Observation {
    unit: Vec<f32>,
    speech: f32,
    /// The voice that it joined when it was heard.
    live: usize,
}

#[derive(Default)]
pub struct Book {
    /// The person can name a voice between any two chunks.
    pub(super) confirmed: std::collections::HashSet<String>,
    voices: Vec<Voice>,
    observations: Vec<Observation>,
    /// The voice that spoke last. A chunk too short to measure belongs to it.
    last: Option<usize>,
    /// Voices merged since the last `take_merges`, as (from, into) indexes.
    merges: Vec<(usize, usize)>,
    /// The highest number of a voice id given so far (`v<n>`), here or through `fresh_id`.
    taken: usize,
}

/// Which voice, whether it was just made, and which observation it left (for the final pass).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pick {
    pub index: usize,
    pub new: bool,
    pub observation: Option<usize>,
}

fn normalized(embedding: &[f32]) -> Option<Vec<f32>> {
    let length = embedding.iter().map(|x| x * x).sum::<f32>().sqrt();
    (length > 1e-6 && embedding.iter().all(|x| x.is_finite())).then(|| embedding.iter().map(|x| x / length).collect())
}

fn distance(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| (x - y) * (x - y)).sum::<f32>().sqrt()
}

fn cosine_distance(a: &[f32], b: &[f32]) -> f32 {
    let (dot, na, nb) = a.iter().zip(b).fold((0.0, 0.0, 0.0), |(d, na, nb), (x, y)| (d + x * y, na + x * x, nb + y * y));
    1.0 - dot / (na.sqrt() * nb.sqrt()).max(1e-9)
}

/// The cosine similarity that `THRESHOLD` stands for between two unit vectors (about 0.752): below it two sounds are
/// not one voice. It is the floor of a voice match after the diarization has named the voices. The speakers helper's
/// scores are cosines of the raw WeSpeaker ResNet34 embeddings of FluidAudio's offline pipeline (`speakerDatabase` and
/// `embedSpans`, no PLDA), the same model as the voices here, so pyannote's number carries over; FluidAudio's own `0.7`
/// belongs to its online `DiarizerManager` (a distance) and is not used.
pub const SAME_VOICE: f32 = 1.0 - THRESHOLD * THRESHOLD / 2.0;

impl Book {
    /// The voices that are still themselves (not merged into another).
    pub fn voices(&self) -> impl Iterator<Item = &Voice> {
        self.voices.iter().filter(|voice| voice.into.is_none())
    }

    pub fn id(&self, index: usize) -> &str {
        &self.voices[index].id
    }

    pub fn voice(&self, index: usize) -> &Voice {
        &self.voices[index]
    }

    /// The voices that did not join another.
    pub fn standing(&self) -> impl Iterator<Item = &Voice> {
        self.voices.iter().filter(|voice| voice.into.is_none())
    }

    /// The voice that spoke last, for audio that cannot be measured.
    pub fn last(&self) -> Option<usize> {
        self.last.map(|index| self.resolve(index))
    }

    /// The voice that an index stands for now (a merged voice is the one it joined).
    pub fn resolve(&self, mut index: usize) -> usize {
        while let Some(next) = self.voices[index].into {
            index = next;
        }
        index
    }

    /// A voice id that no voice of this meeting has had, for a voice that the diarization of the meeting finds.
    pub fn fresh_id(&mut self) -> String {
        self.taken += 1;
        format!("v{}", self.taken)
    }

    /// Voices that were merged since the last call: (from, into) as ids, for the segments already written.
    pub fn take_merges(&mut self) -> Vec<(String, String)> {
        std::mem::take(&mut self.merges).into_iter().map(|(from, into)| (self.voices[from].id.clone(), self.voices[self.resolve(into)].id.clone())).collect()
    }

    /// The voice of one measured sound. An embedding of another size than the first (a different model) is ignored.
    pub fn pick(&mut self, embedding: &[f32], speech_ms: u64) -> Option<Pick> {
        let unit = normalized(embedding)?;
        if self.voices.first().is_some_and(|voice| voice.mean.len() != unit.len()) {
            return None;
        }
        let speech = (speech_ms as f32).max(1.0);
        let nearest = self.voices.iter().enumerate().filter(|(_, voice)| voice.into.is_none()).map(|(index, voice)| (index, distance(&voice.mean, &unit))).min_by(|a, b| a.1.total_cmp(&b.1));
        let crowded = self.voices().count() >= MAX_VOICES;
        let (index, new, learns) = match nearest {
            Some((index, gap)) if gap <= THRESHOLD || crowded => (index, false, true),
            // A short stretch of an unknown sound: the nearest voice speaks it, and the sound does not change that voice.
            Some((index, _)) if speech_ms < ENROLL_MS => (index, false, false),
            _ => {
                let id = self.fresh_id();
                self.voices.push(Voice { id, centroid: unit.clone(), mean: unit.clone(), count: 0.0, speech: 0.0, into: None });
                (self.voices.len() - 1, true, true)
            }
        };
        let observation = if learns {
            let voice = &mut self.voices[index];
            for (m, u) in voice.mean.iter_mut().zip(&unit) {
                *m = (*m * voice.count + u) / (voice.count + 1.0);
            }
            voice.count += 1.0;
            voice.speech += speech;
            voice.centroid = normalized(&voice.mean).unwrap_or_else(|| voice.centroid.clone());
            if self.observations.len() < MAX_KEPT {
                self.observations.push(Observation { unit, speech, live: index });
                Some(self.observations.len() - 1)
            } else {
                None
            }
        } else {
            None
        };
        let index = self.merge_close(index);
        self.last = Some(index);
        Some(Pick { index, new: new && self.voices[index].into.is_none(), observation })
    }

    /// Prefer the confirmed voice, then the older one. Never join two confirmed speakers automatically.
    /// Returns where `index` is after it.
    fn merge_close(&mut self, mut index: usize) -> usize {
        loop {
            let alive: Vec<usize> = (0..self.voices.len()).filter(|i| self.voices[*i].into.is_none()).collect();
            let mut closest: Option<(usize, usize, f32)> = None;
            for (n, &a) in alive.iter().enumerate() {
                for &b in &alive[n + 1..] {
                    let gap = distance(&self.voices[a].mean, &self.voices[b].mean);
                    if gap <= THRESHOLD && closest.is_none_or(|(_, _, best)| gap < best) {
                        let left = self.confirmed.contains(self.id(a));
                        let right = self.confirmed.contains(self.id(b));
                        if !(left && right) {
                            closest = Some(if right { (b, a, gap) } else { (a, b, gap) });
                        }
                    }
                }
            }
            let Some((older, younger, _)) = closest else { return index };
            let (count, extra) = (self.voices[older].count, self.voices[younger].count);
            let mean: Vec<f32> = self.voices[older].mean.iter().zip(&self.voices[younger].mean).map(|(a, b)| (a * count + b * extra) / (count + extra).max(1.0)).collect();
            let speech = self.voices[older].speech + self.voices[younger].speech;
            let voice = &mut self.voices[older];
            voice.centroid = normalized(&mean).unwrap_or_else(|| voice.centroid.clone());
            voice.mean = mean;
            voice.count = count + extra;
            voice.speech = speech;
            self.voices[younger].into = Some(older);
            for observation in &mut self.observations {
                if observation.live == younger {
                    observation.live = older;
                }
            }
            self.merges.push((younger, older));
            if index == younger {
                index = older;
            }
        }
    }

    /// Reunite pieces of the same confirmed speaker. If a cluster mixes two such people,
    /// keep its original assignments and never learn a blended voiceprint under either name.
    fn respect_names(&self, clusters: Vec<Cluster>, observations: &[Reduced]) -> Vec<Cluster> {
        if self.confirmed.is_empty() {
            return clusters;
        }
        let mut kept = Vec::new();
        let mut pinned = std::collections::BTreeMap::<usize, Vec<usize>>::new();
        for cluster in clusters {
            let voice_of = |member: &usize| self.resolve(observations[*member].live);
            let mut named = cluster.members.iter().map(voice_of).filter(|index| self.confirmed.contains(self.id(*index)));
            let Some(first) = named.next() else {
                kept.push(cluster);
                continue;
            };
            if named.all(|voice| voice == first) {
                pinned.entry(first).or_default().extend(cluster.members);
            } else {
                for member in cluster.members {
                    pinned.entry(voice_of(&member)).or_default().push(member);
                }
            }
        }
        kept.extend(pinned.into_iter().map(|(index, members)| Cluster { members, mean: self.voice(index).centroid.clone() }));
        kept
    }

    /// The final pass: pyannote's clustering over every embedding of the meeting. Gives the label of each observation
    /// (by the id of the live voice that holds most of that cluster) and the final voices as (id, unit centroid, speech).
    pub fn finish(&self) -> Finished {
        let observations = reduce(&self.observations);
        let clusters = cluster(&observations.iter().map(|o| (o.unit.clone(), 1.0)).collect::<Vec<_>>());
        let clusters = self.respect_names(clusters, &observations);
        // Prefer the confirmed identity, otherwise the live voice with most speech in the cluster.
        let mut labels: Vec<String> = vec![String::new(); clusters.len()];
        let mut taken: Vec<usize> = Vec::new();
        let mut extra = 0;
        let mut order: Vec<usize> = (0..clusters.len()).collect();
        order.sort_by(|a, b| clusters[*b].members.len().cmp(&clusters[*a].members.len()));
        for &at in &order {
            let mut by_voice: Vec<(usize, f32)> = Vec::new();
            for &member in &clusters[at].members {
                let voice = self.resolve(observations[member].live);
                match by_voice.iter_mut().find(|(v, _)| *v == voice) {
                    Some(entry) => entry.1 += observations[member].speech,
                    None => by_voice.push((voice, observations[member].speech)),
                }
            }
            by_voice.sort_by(|a, b| {
                let named = |index| self.confirmed.contains(self.id(index));
                named(b.0).cmp(&named(a.0)).then_with(|| b.1.total_cmp(&a.1))
            });
            let chosen = by_voice.iter().map(|(v, _)| *v).find(|v| !taken.contains(v));
            labels[at] = match chosen {
                Some(voice) => {
                    taken.push(voice);
                    self.voices[voice].id.clone()
                }
                None => {
                    extra += 1;
                    format!("v{}", self.taken + extra)
                }
            };
        }
        // Where each measured sound ended up, by the voice it joined live and by its place in the original list.
        let mut of_observation: Vec<Option<String>> = vec![None; self.observations.len()];
        let mut of_voice: std::collections::HashMap<usize, Vec<(String, f32)>> = Default::default();
        for (at, cluster) in clusters.iter().enumerate() {
            for &member in &cluster.members {
                for &original in &observations[member].originals {
                    of_observation[original] = Some(labels[at].clone());
                    let voice = self.resolve(self.observations[original].live);
                    let entry = of_voice.entry(voice).or_default();
                    match entry.iter_mut().find(|(l, _)| *l == labels[at]) {
                        Some(e) => e.1 += self.observations[original].speech,
                        None => entry.push((labels[at].clone(), self.observations[original].speech)),
                    }
                }
            }
        }
        let by_live_voice = of_voice
            .into_iter()
            .filter_map(|(voice, mut options)| {
                options.sort_by(|a, b| b.1.total_cmp(&a.1));
                Some((self.voices[voice].id.clone(), options.into_iter().next()?.0))
            })
            .collect();
        let voices = clusters
            .iter()
            .enumerate()
            .filter_map(|(at, cluster)| {
                let speech: f32 = cluster.members.iter().map(|m| observations[*m].speech).sum();
                Some((labels[at].clone(), normalized(&cluster.mean)?, speech as u64))
            })
            .collect();
        Finished { of_observation, by_live_voice, voices }
    }
}

/// What the final pass decided.
pub struct Finished {
    /// The final id of each observation (`Pick::observation`).
    pub of_observation: Vec<Option<String>>,
    /// The final id of a live voice that has no observation of its own (a phrase too short to measure), by live id.
    pub by_live_voice: std::collections::HashMap<String, String>,
    /// The final voices: id, voiceprint (unit), and speech in milliseconds.
    pub voices: Vec<(String, Vec<f32>, u64)>,
}

/// Observations merged to at most `MAX_OBSERVATIONS`: neighbors of one live voice are averaged in turn.
struct Reduced {
    unit: Vec<f32>,
    speech: f32,
    live: usize,
    /// The positions in the original list that this one stands for.
    originals: Vec<usize>,
}

fn reduce(observations: &[Observation]) -> Vec<Reduced> {
    let step = observations.len().div_ceil(MAX_OBSERVATIONS).max(1);
    let mut out: Vec<Reduced> = Vec::new();
    let mut by_voice: std::collections::HashMap<usize, Vec<usize>> = Default::default();
    for (at, observation) in observations.iter().enumerate() {
        by_voice.entry(observation.live).or_default().push(at);
    }
    let mut voices: Vec<_> = by_voice.into_iter().collect();
    voices.sort_by_key(|(voice, _)| *voice);
    for (live, positions) in voices {
        for group in positions.chunks(step) {
            let mut sum = vec![0.0; observations[group[0]].unit.len()];
            let mut speech = 0.0;
            for &at in group {
                sum.iter_mut().zip(&observations[at].unit).for_each(|(s, u)| *s += u);
                speech += observations[at].speech;
            }
            let unit = normalized(&sum).unwrap_or_else(|| observations[group[0]].unit.clone());
            out.push(Reduced { unit, speech, live, originals: group.to_vec() });
        }
    }
    out
}

struct Cluster {
    members: Vec<usize>,
    mean: Vec<f32>,
}

/// pyannote's `AgglomerativeClustering` as `speaker-diarization-3.1` sets it: centroid linkage on unit vectors, cut at
/// `THRESHOLD`, then the small clusters join the nearest large one. Each item is a unit vector and its weight in the
/// count (1 for an embedding). Returns the clusters, the largest first.
fn cluster(items: &[(Vec<f32>, f32)]) -> Vec<Cluster> {
    let n = items.len();
    if n == 0 {
        return Vec::new();
    }
    let mut active: Vec<Option<(Vec<usize>, Vec<f32>)>> = items.iter().enumerate().map(|(i, (u, _))| Some((vec![i], u.clone()))).collect();
    loop {
        let mut closest: Option<(usize, usize, f32)> = None;
        let ids: Vec<usize> = (0..n).filter(|i| active[*i].is_some()).collect();
        for (k, &a) in ids.iter().enumerate() {
            for &b in &ids[k + 1..] {
                let gap = distance(&active[a].as_ref().unwrap().1, &active[b].as_ref().unwrap().1);
                if closest.is_none_or(|(_, _, best)| gap < best) {
                    closest = Some((a, b, gap));
                }
            }
        }
        let Some((a, b, gap)) = closest.filter(|(_, _, gap)| *gap <= THRESHOLD) else { break };
        let _ = gap;
        let (members_b, mean_b) = active[b].take().unwrap();
        let (members_a, mean_a) = active[a].take().unwrap();
        let (na, nb) = (members_a.len() as f32, members_b.len() as f32);
        let mean: Vec<f32> = mean_a.iter().zip(&mean_b).map(|(x, y)| (x * na + y * nb) / (na + nb)).collect();
        active[a] = Some(([members_a, members_b].concat(), mean));
    }
    let mut clusters: Vec<Cluster> = active.into_iter().flatten().map(|(members, mean)| Cluster { members, mean }).collect();
    // Small clusters join the nearest large one, by the cosine distance of their centroids.
    let small_under = MIN_CLUSTER_SIZE.min(((n as f32 * 0.1).round() as usize).max(1));
    let (large, small): (Vec<Cluster>, Vec<Cluster>) = clusters.drain(..).partition(|c| c.members.len() >= small_under);
    let mut clusters = large;
    if clusters.is_empty() {
        // Nothing is large: everything is one voice (pyannote: "all embeddings go to cluster 0").
        let members: Vec<usize> = small.iter().flat_map(|c| c.members.clone()).collect();
        let mean = normalized(&small.iter().fold(vec![0.0; small[0].mean.len()], |mut s, c| {
            s.iter_mut().zip(&c.mean).for_each(|(a, b)| *a += b * c.members.len() as f32);
            s
        }))
        .unwrap_or_else(|| small[0].mean.clone());
        return vec![Cluster { members, mean }];
    }
    for piece in small {
        let nearest = (0..clusters.len()).min_by(|a, b| cosine_distance(&clusters[*a].mean, &piece.mean).total_cmp(&cosine_distance(&clusters[*b].mean, &piece.mean))).unwrap_or(0);
        let target = &mut clusters[nearest];
        let (na, nb) = (target.members.len() as f32, piece.members.len() as f32);
        target.mean = target.mean.iter().zip(&piece.mean).map(|(x, y)| (x * na + y * nb) / (na + nb)).collect();
        target.members.extend(piece.members);
    }
    clusters.sort_by_key(|c| std::cmp::Reverse(c.members.len()));
    clusters
}

/// A voiceprint that a person enrolled (the owner's, "Tú"): an id and its embedding.
pub struct Enrolled {
    pub id: String,
    pub embedding: Vec<f32>,
}

/// An enrolled voice that a sound matches, and how alike they are (cosine similarity).
#[derive(Clone, Debug, PartialEq)]
pub struct Identified {
    pub id: String,
    pub similarity: f32,
}

/// How much a measured sound sounds like the nearest enrolled voice, as a cosine similarity (1 is the same direction).
/// `None` when it cannot be measured or no print has its size.
pub fn likeness(embedding: &[f32], enrolled: &[Enrolled]) -> Option<f32> {
    let unit = normalized(embedding)?;
    enrolled
        .iter()
        .filter_map(|voice| normalized(&voice.embedding).filter(|print| print.len() == unit.len()))
        .map(|print| print.iter().zip(&unit).map(|(a, b)| a * b).sum::<f32>())
        .max_by(f32::total_cmp)
}

/// On the microphone the person is "you" by default: the print was read on another day, often on another input, and
/// one voice measured on two microphones can fall outside `THRESHOLD`. A voice of the microphone is someone else only
/// when it is clearly another voice: this far from the print (a cosine similarity under this) and measured over at
/// least `ROOM_MIN_MS` of speech in its chunk. WeSpeaker's cosine scores of different speakers sit near 0, so this
/// leaves room for the change of microphone and still tells a second person in the room.
pub const DISTINCT: f32 = 0.4;
/// How much speech a voice of the microphone needs in its chunk before it can be called someone else.
pub const ROOM_MIN_MS: u64 = 4_000;

/// Whether a voice of the microphone is someone else than the person with this print (see `DISTINCT`).
pub fn someone_else(likeness: Option<f32>, speech_ms: u64) -> bool {
    speech_ms >= ROOM_MIN_MS && likeness.is_some_and(|likeness| likeness < DISTINCT)
}

/// Which enrolled voice a measured sound is, if any: the nearest one, and only inside the same threshold that joins a
/// sound to a voice in a meeting (`THRESHOLD`; about 0.752 as a cosine similarity). The sound can come from any
/// channel, also the microphone of a room where several people speak: the caller measures each segment, not the chunk.
/// An embedding of another size than the enrolled ones (a different model) matches nothing.
pub fn identify(embedding: &[f32], enrolled: &[Enrolled]) -> Option<Identified> {
    let unit = normalized(embedding)?;
    enrolled
        .iter()
        .filter_map(|voice| {
            let print = normalized(&voice.embedding).filter(|print| print.len() == unit.len())?;
            Some((voice, distance(&print, &unit)))
        })
        .filter(|(_, gap)| *gap <= THRESHOLD)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(voice, gap)| Identified { id: voice.id.clone(), similarity: 1.0 - gap * gap / 2.0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A unit vector at `angle` (radians) in the first two dimensions of 8, plus a little wobble in the others.
    fn at(angle: f32, wobble: f32) -> Vec<f32> {
        let mut v = vec![0.0; 8];
        v[0] = angle.cos();
        v[1] = angle.sin();
        v[5] = wobble;
        v
    }

    #[test]
    fn the_threshold_is_pyannotes_and_means_a_cosine_of_about_075() {
        assert!((THRESHOLD - 0.704_565_5).abs() < 1e-6);
        assert!((SAME_VOICE - 0.7518).abs() < 1e-3);
    }

    #[test]
    fn the_same_voice_keeps_its_name_and_another_voice_gets_a_new_one() {
        let mut book = Book::default();
        let first = book.pick(&at(0.0, 0.05), 4000).unwrap();
        assert_eq!((first.index, first.new), (0, true));
        assert_eq!(book.id(0), "v1");
        assert!(!book.pick(&at(0.2, 0.0), 2500).unwrap().new);
        // A quarter turn away is far outside the threshold (distance 1.41).
        let other = book.pick(&at(std::f32::consts::FRAC_PI_2, 0.0), 3000).unwrap();
        assert_eq!((other.index, other.new), (1, true));
        assert_eq!(book.id(1), "v2");
        assert_eq!(book.pick(&at(1.5, 0.1), 3000).unwrap().index, 1);
        assert_eq!(book.last(), Some(1));
    }

    #[test]
    fn a_short_unknown_sound_does_not_make_a_voice() {
        let mut book = Book::default();
        book.pick(&at(0.0, 0.0), 5000);
        // Far from the only voice, but only 0.9 s of speech: it is spoken by the nearest voice and changes nothing.
        let short = book.pick(&at(std::f32::consts::FRAC_PI_2, 0.0), 900).unwrap();
        assert_eq!((short.index, short.new, short.observation), (0, false, None));
        assert_eq!(book.voices().count(), 1);
        assert!(book.voice(0).centroid[1].abs() < 1e-6, "the voice did not move");
        // The same sound with enough speech is a new voice.
        assert!(book.pick(&at(std::f32::consts::FRAC_PI_2, 0.0), 2500).unwrap().new);
    }

    #[test]
    fn two_voices_that_converge_merge_into_the_older_one() {
        let mut book = Book::default();
        // Two sounds 0.9 apart in angle are 0.87 apart in distance: two voices.
        book.pick(&at(0.0, 0.0), 4000);
        book.pick(&at(0.9, 0.0), 4000);
        assert_eq!(book.voices().count(), 2);
        // Sounds in between pull the means together until they are inside the threshold.
        for _ in 0..6 {
            book.pick(&at(0.45, 0.0), 4000);
        }
        assert_eq!(book.voices().count(), 1, "the voices became one");
        assert_eq!(book.take_merges(), vec![("v2".to_owned(), "v1".to_owned())]);
        assert_eq!(book.resolve(1), 0);
        assert_eq!(book.last(), Some(0));
        assert!(book.take_merges().is_empty());
    }

    #[test]
    fn confirmed_names_outlive_converging_embeddings_live_and_in_the_final_pass() {
        let mut book = Book::default();
        book.pick(&at(0.0, 0.0), 4000);
        book.pick(&at(0.9, 0.0), 4000);
        book.confirmed.extend(["v1".to_owned(), "v2".to_owned()]);
        for _ in 0..6 {
            book.pick(&at(0.45, 0.0), 4000);
        }
        assert!(book.take_merges().is_empty());
        let done = book.finish();
        assert_eq!(done.of_observation[0].as_deref(), Some("v1"));
        assert_eq!(done.of_observation[1].as_deref(), Some("v2"));
        assert_eq!(done.voices.len(), 2);
        assert_ne!(done.voices[0].1, done.voices[1].1);
    }

    #[test]
    fn a_confirmed_younger_voice_wins_over_the_older_unnamed_one() {
        let mut book = Book::default();
        book.pick(&at(0.0, 0.0), 4000);
        book.pick(&at(0.9, 0.0), 4000);
        book.confirmed.insert("v2".to_owned());
        for _ in 0..6 {
            book.pick(&at(0.45, 0.0), 4000);
        }
        assert_eq!(book.take_merges(), [("v1".to_owned(), "v2".to_owned())]);
        assert_eq!(book.resolve(0), 1);
        assert!(book.finish().of_observation.iter().all(|label| label.as_deref() == Some("v2")));
    }

    #[test]
    fn the_final_pass_joins_what_the_live_order_split_and_keeps_names() {
        let mut book = Book::default();
        // The same person is heard far from where she began, so the live book made two voices of her (v1 and v2), and
        // then a third person (v3) speaks.
        let order = [(0.0, 3000), (1.1, 3000), (0.0, 3000), (1.1, 6000), (2.8, 5000)];
        let mut picks = Vec::new();
        for (angle, ms) in order {
            picks.push(book.pick(&at(angle, 0.0), ms).unwrap());
        }
        assert_eq!(book.voices().count(), 3);
        // Sounds of the first person that sit between the two bring them together in the final pass: 12 or more
        // embeddings make a large cluster, so the pass is the same one that the live merge runs, over all of them.
        for _ in 0..12 {
            book.pick(&at(0.55, 0.0), 3000);
        }
        // A voice heard once is small, and pyannote joins it to a large one; the third person speaks more than that.
        for _ in 0..4 {
            book.pick(&at(2.8, 0.0), 3000);
        }
        let finished = book.finish();
        let labels: Vec<_> = finished.of_observation.iter().flatten().collect();
        assert!(!labels.is_empty());
        let voices: Vec<&str> = finished.voices.iter().map(|(id, _, _)| id.as_str()).collect();
        assert_eq!(voices.len(), 2, "two people, {voices:?}");
        assert!(voices.contains(&"v1") && voices.iter().any(|id| *id != "v1"));
    }

    #[test]
    fn small_clusters_join_the_nearest_large_one() {
        // 20 embeddings of one person, 1 of a third direction: the lone one is small and joins the large cluster.
        let mut items: Vec<(Vec<f32>, f32)> = (0..20).map(|i| (at(i as f32 * 0.01, 0.0), 1.0)).collect();
        items.push((at(2.0, 0.0), 1.0));
        let clusters = cluster(&items);
        assert_eq!(clusters.len(), 1);
        assert_eq!(clusters[0].members.len(), 21);
        // Two large groups stay two.
        let mut items: Vec<(Vec<f32>, f32)> = (0..15).map(|i| (at(i as f32 * 0.01, 0.0), 1.0)).collect();
        items.extend((0..15).map(|i| (at(2.5 + i as f32 * 0.01, 0.0), 1.0)));
        assert_eq!(cluster(&items).len(), 2);
    }

    #[test]
    fn a_sound_that_cannot_be_measured_is_ignored() {
        let mut book = Book::default();
        assert_eq!(book.pick(&[], 5000), None);
        assert_eq!(book.pick(&[0.0; 8], 5000), None);
        assert_eq!(book.pick(&[f32::NAN; 8], 5000), None);
        book.pick(&at(0.0, 0.0), 5000);
        assert_eq!(book.pick(&[1.0, 0.0], 5000), None, "another size is not this model");
        assert_eq!(book.voices().count(), 1);
    }

    #[test]
    fn a_crowd_over_the_limit_joins_the_nearest_voice() {
        let mut book = Book::default();
        for i in 0..MAX_VOICES {
            let mut v = vec![0.0; MAX_VOICES + 1];
            v[i] = 1.0;
            assert!(book.pick(&v, 3000).unwrap().new);
        }
        let mut v = vec![0.0; MAX_VOICES + 1];
        v[MAX_VOICES] = 1.0;
        assert!(!book.pick(&v, 3000).unwrap().new);
        assert_eq!(book.voices().count(), MAX_VOICES);
    }

    #[test]
    fn an_enrolled_voice_is_found_inside_the_threshold_only() {
        let enrolled = vec![
            Enrolled { id: "me".into(), embedding: at(0.0, 0.0) },
            Enrolled { id: "other".into(), embedding: at(2.0, 0.0) },
        ];
        let found = identify(&at(0.1, 0.0), &enrolled).unwrap();
        assert_eq!(found.id, "me");
        assert!(found.similarity > SAME_VOICE);
        assert_eq!(identify(&at(1.0, 0.0), &enrolled), None, "between two voices and near neither");
        assert_eq!(identify(&[1.0, 0.0], &enrolled), None, "another model");
        assert_eq!(identify(&[], &enrolled), None);
    }
}
