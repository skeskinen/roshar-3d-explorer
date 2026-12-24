//! Joints, and the measures of a body.

use glam::Vec3;

/// Parents come before their children. Left before right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Joint {
    /// On the ground under the figure.
    Root,
    Pelvis,
    Spine,
    Chest,
    Neck,
    Head,
    ClavicleL,
    UpperArmL,
    ForearmL,
    HandL,
    ClavicleR,
    UpperArmR,
    ForearmR,
    HandR,
    ThighL,
    ShinL,
    FootL,
    ToesL,
    ThighR,
    ShinR,
    FootR,
    ToesR,
    /// What the figure holds.
    Held,
}

pub const JOINTS: usize = 23;

impl Joint {
    pub const ALL: [Joint; JOINTS] = {
        use Joint::*;
        [
            Root, Pelvis, Spine, Chest, Neck, Head, ClavicleL, UpperArmL, ForearmL, HandL,
            ClavicleR, UpperArmR, ForearmR, HandR, ThighL, ShinL, FootL, ToesL, ThighR, ShinR,
            FootR, ToesR, Held,
        ]
    };

    pub fn parent(self) -> Option<Joint> {
        use Joint::*;
        Some(match self {
            Root => return None,
            Pelvis => Root,
            Spine | ThighL | ThighR => Pelvis,
            Chest => Spine,
            Neck | ClavicleL | ClavicleR => Chest,
            Head => Neck,
            UpperArmL => ClavicleL,
            ForearmL => UpperArmL,
            HandL => ForearmL,
            UpperArmR => ClavicleR,
            ForearmR => UpperArmR,
            HandR => ForearmR,
            ShinL => ThighL,
            FootL => ShinL,
            ToesL => FootL,
            ShinR => ThighR,
            FootR => ShinR,
            ToesR => FootR,
            Held => HandR,
        })
    }
}

/// Height of the body all measures and movements are given for.
pub(crate) const REFERENCE_M: f32 = 1.75;

/// How one figure differs from the reference body.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Body {
    pub height_m: f32,
    /// Breadth of shoulders and hips, 1 for ordinary.
    pub build: f32,
    /// Thickness of the limbs, for the meshes.
    pub limbs: f32,
}

impl Default for Body {
    fn default() -> Self {
        Self {
            height_m: REFERENCE_M,
            build: 1.0,
            limbs: 1.0,
        }
    }
}

impl Body {
    /// Lengths in relation to the reference body.
    pub fn scale(&self) -> f32 {
        self.height_m / REFERENCE_M
    }

    /// Where a joint sits on its parent when the figure stands straight with its arms down. All joints are turned
    /// like the body then, so limbs point along `-z` and feet along `x`.
    pub fn offset(&self, j: Joint) -> Vec3 {
        use Joint::*;
        let (hip, neck, shoulder) = (0.088 * self.build, 0.028, 0.158 * self.build);
        self.scale()
            * match j {
                Root | Held => Vec3::ZERO,
                Pelvis => Vec3::new(0.0, 0.0, 0.9275),
                Spine => Vec3::new(-0.01, 0.0, 0.105),
                Chest => Vec3::new(-0.005, 0.0, 0.165),
                Neck => Vec3::new(-0.005, 0.0, 0.275),
                Head => Vec3::new(0.012, 0.0, 0.095),
                ClavicleL => Vec3::new(0.0, neck, 0.215),
                ClavicleR => Vec3::new(0.0, -neck, 0.215),
                UpperArmL => Vec3::new(-0.01, shoulder, -0.012),
                UpperArmR => Vec3::new(-0.01, -shoulder, -0.012),
                ForearmL | ForearmR => Vec3::new(0.0, 0.0, -0.3255),
                HandL | HandR => Vec3::new(0.0, 0.0, -0.2555),
                ThighL => Vec3::new(0.0, hip, 0.0),
                ThighR => Vec3::new(0.0, -hip, 0.0),
                ShinL | ShinR => Vec3::new(0.0, 0.0, -THIGH),
                FootL | FootR => Vec3::new(0.0, 0.0, -SHIN),
                ToesL | ToesR => Vec3::new(BALL, 0.0, -ANKLE),
            }
    }
}

pub(crate) const THIGH: f32 = 0.429;
pub(crate) const SHIN: f32 = 0.4305;
/// Height of the ankle, and how far the heel and the ball of the foot lie from under it.
pub(crate) const ANKLE: f32 = 0.068;
pub(crate) const HEEL: f32 = -0.060;
pub(crate) const BALL: f32 = 0.125;
