//! The same streaming disc reader serves native storage and OPFS.
use anyhow::Result;
use ok_converter_common::{disc::Disc, io::Vfs};

pub fn convert(disc: &Disc, out: &dyn Vfs, log: &dyn Fn(&str)) -> Result<()> {
    log("[1/2] Reading Tobal 2 fighters and arena");
    ok_tobal2_converter::play::from_disc(disc, |name, data| out.write(name, data))
}
