//! The pak builders this OpenKumite is built with. This list and `Cargo.toml` beside it are the only places that name
//! them: everything else sees [`PakBuilder`].

pub use ok_pak_common::builder::*;
pub use ok_pak_common::cli::build_file;

macro_rules! builders {
    ($($builder:path),* $(,)?) => {
        const ALL: &[&dyn PakBuilder] = &[$(&$builder),*];

        /// Every game a pak can be made of, in the order players see.
        // (not through ALL: a browser's app, which only lists the games, would hold every converter)
        pub fn games() -> Vec<&'static Game> {
            [$($builder.games()),*].into_iter().flatten().collect()
        }

        /// What a player of `game` saved before it was a pak.
        pub fn old_saves(game: &str, kept: &dyn Saves) -> Vec<OldSave> {
            $(if $builder.games().iter().any(|g| g.id == game) {
                return $builder.old_saves(game, kept);
            })*
            Vec::new()
        }
    };
}

builders![
    ok_tekken_pak_builder::Tekken,
    ok_vf4_pak_builder::Vf4,
    ok_soulcalibur2_pak_builder::Soulcalibur2,
    ok_doa2_pak_builder::Doa2,
    ok_tobal2_pak_builder::Tobal2,
    ok_bloody_roar_pak_builder::BloodyRoar,
    ok_crossfight_pak_builder::Crossfight,
];

/// The builder of this game.
pub fn builder(game: &str) -> Option<&'static dyn PakBuilder> {
    ALL.iter().copied().find(|b| b.games().iter().any(|g| g.id == game))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The app keeps a pak by its game's id and a chosen copy by its input's.
    #[test]
    fn ids_name_one_game_and_one_copy() {
        let games = games();
        for (k, g) in games.iter().enumerate() {
            assert!(games[..k].iter().all(|o| o.id != g.id), "{} twice", g.id);
            assert!(g.id.bytes().all(|c| matches!(c, b'a'..=b'z' | b'0'..=b'9' | b'_')), "{}", g.id);
            assert!(!g.inputs.is_empty() && builder(g.id).is_some(), "{}", g.id);
            for (k, i) in g.inputs.iter().enumerate() {
                assert!(g.inputs[..k].iter().all(|o| o.id != i.id), "{}: {} twice", g.id, i.id);
                assert!(i.bytes > i.optional.iter().map(|p| p.bytes).sum(), "{}: {}", g.id, i.id);
                // the same copy is asked for in the same way everywhere
                let same = games.iter().flat_map(|g| g.inputs).filter(|o| o.id == i.id);
                assert!(same.into_iter().all(|o| (o.name, o.kind, o.types) == (i.name, i.kind, i.types)), "{}: {}", g.id, i.id);
            }
        }
        assert!(builder("nothing").is_none());
    }
}
