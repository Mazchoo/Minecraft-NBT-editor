//! Writing editor data to external files: structure `.nbt` files, and
//! Wavefront `.obj` and binary glTF `.glb` models. Both kinds of model are
//! written from the one surface that [`surface`] builds.

pub mod glb;
pub mod nbt;
pub mod obj;
mod surface;
