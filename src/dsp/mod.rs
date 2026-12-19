pub mod delay;
pub(crate) mod envelope;
pub mod filter;
pub mod modulation;
pub mod noise;
pub(crate) mod oscillator;
pub(crate) use envelope::Envelope;
pub(crate) use oscillator::sample as osc;
