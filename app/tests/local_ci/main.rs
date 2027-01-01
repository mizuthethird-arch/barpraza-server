//! `scripts/make/ci.sh`: every step of the workflow on the own machine, on the merge with the
//! newest dev. It runs in planted repositories with stand-ins for docker and make. git is real.

mod caller;
mod image;
mod merge;
mod planted;
mod steps;
