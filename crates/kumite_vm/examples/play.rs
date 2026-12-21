//! Run a pak's logic without a window, player 1's buttons from a list: `play GAME.pak TICKS [BUTTONS,...]`. Prints
//! what the game logs and how long its ticks take.
use anyhow::{Context, Result};
use kumite_sdk::{Call, Draw, Input};
use kumite_vm::{Host, Vm};
use std::{fs::File, io::BufReader, time::Instant};

struct Bare {
    pak: kumite_pak::Pak<BufReader<File>>,
    input: Input,
    picture: Vec<Draw>,
}
impl Host for Bare {
    fn call(&mut self, call: Call) -> Option<Vec<u8>> {
        match call {
            Call::Log(s) => println!("{s}"),
            Call::Input => return postcard::to_allocvec(&self.input).ok(),
            Call::FileSize(p) => return postcard::to_allocvec(&(self.pak.read(p).ok()?.len() as u64)).ok(),
            Call::FileRead { path, from, len } => return self.pak.read(path).ok()?.get(from as usize..)?.get(..len as usize).map(<[u8]>::to_vec),
            Call::Draw(d) => self.picture = d,
            Call::SaveRead(_) | Call::RoomOpen { .. } => return None,
            _ => {}
        }
        Some(Vec::new())
    }
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let path = args.first().context("usage: play GAME.pak TICKS [BUTTONS,...]")?;
    let ticks: usize = args.get(1).map_or(Ok(600), |s| s.parse())?;
    let pads: Vec<u16> = args.get(2).map_or(Ok(vec![0]), |s| s.split(',').map(str::parse).collect())?;
    let mut pak = kumite_pak::Pak::open(BufReader::new(File::open(path)?))?;
    let (name, logic) = (pak.manifest().name.clone(), pak.logic()?);
    let t = Instant::now();
    let mut vm = pollster::block_on(Vm::new(&logic, Bare { pak, input: Input::default(), picture: Vec::new() }))?;
    let compiled = t.elapsed();
    vm.start()?;
    let mut worst = std::time::Duration::ZERO;
    let t = Instant::now();
    for i in 0..ticks {
        vm.host(|h| h.input.pads[0] = pads[i / 20 % pads.len()]);
        let one = Instant::now();
        vm.tick()?;
        vm.draw([640., 480.])?;
        worst = worst.max(one.elapsed());
    }
    let shapes = vm.host(|h| h.picture.len());
    println!("{name}: compiled in {compiled:.1?}, {ticks} ticks and pictures of {shapes} shapes, {:.1?} each, at most {worst:.1?}", t.elapsed() / ticks.max(1) as u32);
    Ok(())
}
