//! A deterministic roll identified by its seed, subject, tick and purpose (milestone 15, D15).

fn mix(mut value: u64) -> u64 {
    value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    value ^ (value >> 31)
}

pub(crate) fn roll(seed: u64, subject: u64, tick: u64, purpose: u64) -> u64 {
    mix(mix(mix(mix(seed) ^ subject) ^ tick) ^ purpose)
}

/// Rejection sampling on an inclusive range whose width fits in a u64.
pub(crate) fn inclusive(
    seed: u64,
    subject: u64,
    tick: u64,
    purpose: u64,
    min: u64,
    max: u64,
) -> u64 {
    let width = max - min + 1;
    let threshold = width.wrapping_neg() % width;
    let mut counter = 0;
    loop {
        let sample = roll(seed, subject, tick, mix(purpose ^ counter));
        if sample >= threshold {
            return min + sample % width;
        }
        counter += 1;
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rolls_follow_the_seed() {
        let first = roll(7, 4, 50, 1);
        assert_ne!(roll(8, 4, 50, 1), first);
        assert_ne!(roll(7, 4, 50, 2), first);
        let _ = roll(7, 5, 50, 1);
        assert_eq!(roll(7, 4, 50, 1), first);
    }
}
