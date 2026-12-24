# Characters: skeleton and movement

How figures should be built and animated. Everything is made in code: no animation files, no motion
capture clips at run time.

## Principles

1. **A pose is a function of a small state.** The state holds position, heading, velocity, look
   direction, stride count, the current action with its start time, what is held, and the figure's looks.
   Given the same state and clock, the same pose comes out. This makes figures cheap to store, easy to
   test and possible to place in a scene file.
2. **A thin layer remembers.** On top sits an optional follower, one per near figure, that keeps feet
   planted, eases changes and adds lag. A far figure goes without it. A follower that is new or missed
   frames starts from the state as it is.
3. **No drawing in this crate.** It hands out a pose: one position and rotation per joint, plus the body
   and its looks. The renderer does the rest.

## Skeleton

23 joints, parents first: root (on the ground), pelvis, spine, chest, neck, head; on each side
clavicle, upper arm, forearm, hand, thigh, shin, foot, toes; and one joint for what is held.

- Body frame: `x` forward, `y` left, `z` up, metres, origin on the ground under the figure.
- Reference body 1.75 m tall with ordinary adult proportions (Drillis and Contini): hips at 0.53 of the
  height, shoulders at 0.80. Everyone else is scaled from it: height, build, limb thickness.
- All meshes are built on the reference body at rest, so clothes and armour fit every figure.

## From targets to a pose

Movement never sets joint angles for limbs. It sets **targets**: where the pelvis is and how it is
turned, the turns of spine, chest, neck, head and clavicles, where each wrist and ankle should be with a
direction for the elbow or knee, and how much weight each foot carries.

1. Each layer produces targets: standing, moving, then one action at a time. Layers blend as targets.
2. Lower the pelvis until the feet that carry weight are within reach.
3. Lay the trunk joint by joint from the root.
4. Solve each arm and leg as two bones reaching for its target, bending toward the given direction.
   Straighten softly near full reach, so knees don't snap.

Blend directions as rotations, not by averaging vectors, or an elbow flips when two of them are opposite.

## Walking and running

- The cycles in `gait.rs` are drawn by hand, because the open recordings below could not be reached when they
  were made. Better: measured cycles, a walk at 1.4 m/s, a jog at 3.6 and a sprint at 9.5, each as 16 samples per
  stride of pelvis, trunk, arm and leg angles. Store lengths relative to leg length, so short and tall
  figures both look right. Open data to take them from:
  - walking: Van Criekinge et al. 2023, doi:10.1038/s41597-023-02767-y (CC0)
  - running: Fukuchi et al. 2017, PeerJ, figshare 4543435 (CC BY, needs credit)
- Blend the cycles by speed. Warp their phases first so that the feet leave the ground at the same
  moment, otherwise a standing leg blends with a swinging one.
- The state counts strides, `speed / stride length` per second, a whole number at each left footfall.
- A foot on the ground moves back exactly as fast as the body moves forward, so it never slides. A foot in
  the air follows the measured path, bent to start where it left the ground and end where it lands.
- Ground: sample the height under both footholds and along the swing. Lift the swinging foot over what
  stands in the way, turn the planted foot to the slope, and keep footholds off edges. Uphill shortens
  the stride and leans the trunk forward; downhill does the opposite.

## Standing and changes

- Standing: breathing, weight shifting slowly from foot to foot, small looks around, blinking. Give each
  figure its own offset so a crowd isn't in step.
- When the state jumps, for example into a new action, keep the difference between the old and new targets
  and let it spring back to zero over about a third of a second. Nothing pops, and no pair of actions
  needs its own transition.
- Ease changes of speed over a tenth of a second or so and lean into them. Let hands trail the body by at
  most a hand's width.
- Turning on the spot takes steps; feet don't spin on the ground.

## Actions

`Act` holds the ones that go on for as long as one likes: talking, carrying, standing guard, a drill. They set
targets for hands, trunk and gaze on the figure's clock, on top of standing and walking. What follows is for
actions that meet something in the world, which are still to be made.

An action is a set of keys on a clock measured from its key moment, such as a strike landing. Each key
holds the whole body's targets in units of the figure's own arm and leg lengths, so one action fits every
body. Splines run between keys. An action has a strength and a point in the world, so a hand meets what
it reaches for. Write keys by hand, look at strips of pictures, and correct them.

## Drawing

- One mesh per kind of body, each vertex carried by up to four joints, drawn instanced. It is made at load from
  solid shapes on the joints that flow into each other: `crates/roshar-render/src/figures`.
- Each figure is a row in a small float texture: three texels per joint for its matrix, relative to the
  camera, then colours and what it wears. The vertex shader reads the row. This works in WebGL2, where
  storage buffers don't exist.
- All clothing and armour is in the mesh; pieces a figure doesn't have are folded away in the vertex
  shader. Mix looks from a seed, so a crowd differs without extra meshes.
- Three or so levels of detail. Pose distant figures only every few frames and draw them between two
  poses.
- Long hair, kilts and cloaks: a few points on chains, pulled back toward the shape the pose gives them,
  kept out of the body, and limited in how far they may stray, so they can never explode.
- Creatures with many legs reuse targets, reaching and planted feet, with their own skeleton and a wave
  of steps running along the body.
  The bandback does this: `roshar_figure::beast`, with its cart on a shaft behind it.

## What to test

Measure it; still pictures hide bad movement. Over speeds from 0 to 9.5 m/s, on flat, sloping and stepped
ground, at 60 frames a second:

- a planted foot slides less than 5 mm and stays within 2 cm of the ground
- knees and elbows stay within what a body can do and never flip from one frame to the next
- no joint jumps between frames, also when starting, stopping, turning and changing action
- hands don't pass through the body, and feet not through each other
- the same state always gives the same pose
