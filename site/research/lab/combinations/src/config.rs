use crate::codec::Codec;
use crate::transform::Transform;

const KIB: usize = 1024;
pub(crate) const CDC_MIN: usize = 16 * KIB;
pub(crate) const CDC_AVG: usize = 64 * KIB;
pub(crate) const CDC_MAX: usize = 256 * KIB;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) enum Boundary {
    File,
    Fixed(usize),
    Solid,
    Cdc,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) enum Order {
    Path,
    Suffix,
}

/// One benchmark configuration. Its ID describes the encoder recipe.
#[derive(Clone, Debug)]
pub struct Config {
    pub id: String,
    pub(crate) order: Order,
    pub(crate) boundary: Boundary,
    pub(crate) codec: Codec,
    pub(crate) transform: Transform,
    pub(crate) raw_fallback: bool,
    pub(crate) dedup: bool,
    pub(crate) sampled_selection: bool,
}

impl Config {
    fn new(order: Order, boundary: Boundary, codec: Codec) -> Self {
        let order_name = match order {
            Order::Path => "path",
            Order::Suffix => "suffix",
        };
        let layout = match boundary {
            Boundary::File => "file".to_owned(),
            Boundary::Fixed(size) => format!("{order_name}-{}k", size / KIB),
            Boundary::Solid => format!("{order_name}-solid"),
            Boundary::Cdc => format!("{order_name}-cdc64k"),
        };
        Self {
            id: format!("{layout}-{}", codec.name()),
            order,
            boundary,
            codec,
            transform: Transform::Identity,
            raw_fallback: false,
            dedup: false,
            sampled_selection: false,
        }
    }

    fn with_transform(mut self, transform: Transform) -> Self {
        self.id.push('-');
        self.id.push_str(transform.name());
        self.transform = transform;
        self
    }

    fn with_raw_fallback(mut self) -> Self {
        self.id.push_str("-raw");
        self.raw_fallback = true;
        self
    }

    fn with_dedup(mut self) -> Self {
        self.id.push_str("-dedup");
        self.dedup = true;
        self
    }
}

/// The fixed screening matrix. Several policies intentionally become equivalent
/// on single files, where layout choices have fewer degrees of freedom.
pub fn configs() -> Vec<Config> {
    use Boundary::{Cdc, File, Fixed, Solid};
    use Codec::{Deflate, Lz4, Store, Zstd};
    use Order::{Path, Suffix};

    let small = Fixed(64 * KIB);
    let medium = Fixed(256 * KIB);
    let large = Fixed(1024 * KIB);
    // Paired stage 1: compression history, extent size, and suffix ordering.
    let mut configs = Vec::new();
    for (order, boundary) in [
        (Path, File),
        (Path, Solid),
        (Path, small),
        (Path, medium),
        (Path, large),
        (Suffix, medium),
        (Suffix, large),
    ] {
        for codec in [Zstd(1), Zstd(3), Zstd(8), Lz4, Deflate] {
            configs.push(Config::new(order, boundary, codec));
        }
    }
    configs.extend([
        Config::new(Path, File, Store),
        Config::new(Path, Solid, Store),
    ]);

    // Paired stage 2: byte planes and reversible numeric prediction.
    for (boundary, codec) in [(Solid, Zstd(3)), (medium, Zstd(3)), (medium, Lz4)] {
        for transform in [
            Transform::Shuffle4,
            Transform::Shuffle8,
            Transform::Delta4Shuffle4,
            Transform::Xor8Shuffle8,
        ] {
            configs.push(Config::new(Path, boundary, codec).with_transform(transform));
        }
    }
    for boundary in [Solid, medium] {
        for transform in [
            Transform::Delta4,
            Transform::DeltaLag16,
            Transform::DeltaLag16Shuffle4,
            Transform::XorLag16Shuffle4,
        ] {
            configs.push(Config::new(Path, boundary, Zstd(3)).with_transform(transform));
        }
    }
    // Schema-informed SAO recipes preserve 28 header bytes per frame.
    // A blind transpose and an unfiltered frame are paired controls.
    for boundary in [File, Solid] {
        for transform in [
            Transform::Shuffle28,
            Transform::SaoShuffle28,
            Transform::SaoByteDeltaShuffle28,
        ] {
            configs.push(Config::new(Path, boundary, Zstd(3)).with_transform(transform));
        }
    }

    // Paired stage 3: charge full codec trials even when a raw frame wins.
    for (boundary, codec) in [
        (Solid, Zstd(3)),
        (small, Zstd(3)),
        (small, Lz4),
        (medium, Deflate),
        (medium, Zstd(1)),
        (medium, Zstd(3)),
    ] {
        configs.push(Config::new(Path, boundary, codec).with_raw_fallback());
    }

    // Paired stage 4: equal target size, same codec, with/without exact reuse.
    for codec in [Store, Lz4, Zstd(3)] {
        let fixed = Config::new(Path, small, codec);
        let cdc = Config::new(Path, Cdc, codec);
        let (fixed, cdc) = if codec == Store {
            configs.push(fixed.clone());
            (fixed, cdc)
        } else {
            (fixed.with_raw_fallback(), cdc.with_raw_fallback())
        };
        configs.extend([fixed.with_dedup(), cdc.clone(), cdc.with_dedup()]);
    }
    let mut sampled = Config::new(Path, medium, Zstd(3));
    sampled.id = "auto-sampled-v1".into();
    sampled.sampled_selection = true;
    configs.push(sampled);
    configs
}
