use super::*;
use kumite_game::tobal2::{
    fight::catalog,
    quest::{
        field::{Event, Place},
        items::Item,
    },
};
use kumite_sdk::Call;
use std::path::PathBuf;

fn menu(root: &Path) -> Result<Menu> {
    let mut menu = Menu::new(false);
    menu.roster = catalog(root)?;
    menu.adventure = Adventure::open(root);
    Ok(menu)
}
fn select(root: &Path, menu: &Menu, rule: Rule) -> Result<Party> {
    let mut p = Party::new("");
    p.rule = rule;
    p.resume = false;
    p.row = 4;
    p.setup(root, menu, 257, 540)?;
    assert_eq!(p.phase, Phase::Select);
    p.select(root, menu, [128, 64, 2, 256])?;
    assert_eq!(p.picks[0].slot, 1);
    assert_eq!(p.picks[1].slot, 0);
    assert_eq!(p.ready, [false, false, false, true]);
    p.select(root, menu, [1; 4])?;
    Ok(p)
}
#[test]
fn invalid_multiplayer_setup_is_rejected() {
    let mut p = Party::new("");
    let menu = Menu::new(false);
    let s = Setup { rule: Rule::Free, stage: STAGES.len(), seed: 0, roster: vec![usize::MAX], progress: vec![] };
    assert!(p.start(Path::new(""), &menu, s).is_err());
    assert!(p.resume(Path::new(""), vec![]).is_err());
}
#[test]
fn three_four_and_team_limits() {
    let mut p = Party::new("");
    let m = Menu::new(false);
    let path = Path::new("");
    p.setup(path, &m, 32, 1).unwrap();
    p.setup(path, &m, 64, 1).unwrap();
    assert_eq!(p.count, 3);
    p.setup(path, &m, 16, 1).unwrap();
    p.setup(path, &m, 128, 1).unwrap();
    assert_eq!((p.rule, p.count), (Rule::Teams, 4));
}
#[test]
#[ignore = "requires OK_TOBAL2_EXPORT"]
fn tobal2_play_both_four_player_modes_on_disc() -> Result<()> {
    let root = PathBuf::from(std::env::var_os("OK_TOBAL2_EXPORT").context("disc")?);
    let m = menu(&root)?;
    for rule in [Rule::Free, Rule::Teams] {
        let mut p = select(&root, &m, rule)?;
        assert_eq!(p.phase, Phase::Battle);
        for _ in 0..5401 {
            let g = p.battle.as_ref().context("match")?;
            let pads = std::array::from_fn(|i| g.cpu(i, 2));
            p.step(&root, &m, pads, 0)?;
            if p.phase == Phase::Result {
                break;
            }
        }
        let g = p.battle.as_ref().context("result")?;
        assert_eq!(p.phase, Phase::Result);
        assert!(g.hits.iter().sum::<u16>() > 0);
        p.step(&root, &m, Default::default(), 0)?;
        p.step(&root, &m, [Pad { start: true, ..Default::default() }; 4], 0)?;
        assert_eq!(p.phase, Phase::Select);
    }
    Ok(())
}
#[test]
#[ignore = "requires OK_TOBAL2_EXPORT"]
fn tobal2_four_heroes_collect_fight_and_resume() -> Result<()> {
    let saves = std::rc::Rc::new(std::cell::RefCell::new(std::collections::HashMap::new()));
    kumite_sdk::set_handler(move |call| match call {
        Call::SaveWrite { name, data } => {
            saves.borrow_mut().insert(name.to_owned(), data.to_vec());
            Some(vec![])
        }
        Call::SaveRead(name) => saves.borrow().get(name).cloned(),
        _ => Some(vec![]),
    });
    let root = PathBuf::from(std::env::var_os("OK_TOBAL2_EXPORT").context("disc")?);
    let m = menu(&root)?;
    let mut p = select(&root, &m, Rule::Quest)?;
    assert_eq!(p.phase, Phase::Field);
    let idle = Default::default();
    for b in [8, 1, 2, 1] {
        p.explore(&root, idle, [b, 0, 0, 0])?;
    }
    assert_eq!(p.heroes[1].progress.quest.as_ref().unwrap().place, Place::Dungeon);
    let sites = p.heroes[0].adventure.field.as_ref().unwrap().sites.clone();
    let item = sites.iter().find(|s| matches!(s.event, Event::Pickup(_))).context("pickup")?;
    let monster = sites.iter().find(|s| matches!(s.event, Event::Encounter(_))).context("encounter")?;
    let bags: Vec<_> = p.heroes.iter().map(|m| m.progress.quest.as_ref().unwrap().pack.bag.len()).collect();
    p.heroes[1].progress.quest.as_mut().unwrap().pos = item.at;
    p.explore(&root, idle, [0, 1, 0, 0])?;
    for (i, m) in p.heroes.iter().enumerate() {
        assert_eq!(m.progress.quest.as_ref().unwrap().pack.bag.len(), bags[i] + usize::from(i == 1));
    }
    p.heroes[2].progress.quest.as_mut().unwrap().pack.insert(Item::Ruby);
    p.heroes[3].progress.quest.as_mut().unwrap().pos = monster.at;
    p.explore(&root, idle, [0, 0, 0, 1])?;
    assert_eq!(p.phase, Phase::Battle);
    assert_eq!(p.battle.as_ref().unwrap().players.len(), 5);
    p.battle.as_mut().unwrap().players[4].hp = 0;
    p.step(&root, &m, idle, 0)?;
    assert_eq!(p.phase, Phase::Result);
    p.finish_encounter(&root)?;
    assert_eq!(p.phase, Phase::Field);
    let data = saved(4, false).context("party checkpoint")?;
    let mut reload = Party::new("");
    reload.rule = Rule::Quest;
    reload.resume(&root, serde_json::from_slice(&data)?)?;
    for (a, b) in p.heroes.iter().zip(&reload.heroes) {
        let q = b.progress.quest.as_ref().unwrap();
        assert!(q.key);
        assert_eq!(a.progress.quest.as_ref().unwrap().hero, q.hero);
        assert_eq!(a.progress.quest.as_ref().unwrap().pack.bag, q.pack.bag);
    }
    assert!(m.progress.quest.is_none());
    Ok(())
}
