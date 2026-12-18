#[derive(Clone, Copy, Debug)]
pub(crate) enum Stage {
    Idle,
    Attack,
    Decay,
    Sustain,
    Release,
}
#[derive(Clone, Copy, Debug)]
pub(crate) struct Envelope {
    level: f32,
    stage: Stage,
    release_start: f32,
}
impl Default for Envelope {
    fn default() -> Self {
        Self {
            level: 0.0,
            stage: Stage::Idle,
            release_start: 0.0,
        }
    }
}
impl Envelope {
    pub(crate) fn is_idle(&self) -> bool {
        matches!(self.stage, Stage::Idle)
    }
    pub(crate) fn on(&mut self) {
        self.level = 0.0;
        self.stage = Stage::Attack
    }
    pub(crate) fn off(&mut self) {
        if !matches!(self.stage, Stage::Idle | Stage::Release) {
            self.release_start = self.level;
            self.stage = Stage::Release
        }
    }
    pub(crate) fn tick(
        &mut self,
        attack: f32,
        decay: f32,
        sustain: f32,
        release: f32,
        sr: f32,
    ) -> f32 {
        match self.stage {
            Stage::Idle => {}
            Stage::Attack => {
                if attack == 0.0 {
                    self.level = 1.0;
                    self.stage = Stage::Decay
                } else {
                    self.level += 1.0 / (sr * attack);
                    if self.level >= 1.0 {
                        self.level = 1.0;
                        self.stage = Stage::Decay
                    }
                }
            }
            Stage::Decay => {
                if decay == 0.0 {
                    self.level = sustain;
                    self.stage = Stage::Sustain
                } else {
                    self.level -= (1.0 - sustain) / (sr * decay);
                    if self.level <= sustain {
                        self.level = sustain;
                        self.stage = Stage::Sustain
                    }
                }
            }
            Stage::Sustain => self.level = sustain,
            Stage::Release => {
                if release == 0.0 {
                    self.level = 0.0;
                    self.stage = Stage::Idle
                } else {
                    self.level -= self.release_start / (sr * release);
                    if self.level <= 0.0 {
                        self.level = 0.0;
                        self.stage = Stage::Idle
                    }
                }
            }
        }
        self.level
    }
}
