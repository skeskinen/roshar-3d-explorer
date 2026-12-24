// Runs the explorer's program once more to build landscape: see apps/roshar-window/src/web.rs.
import init from "./roshar-window.js";

const early = [];
let ready = false;

function reply(job) {
  const answer = self.answer(job);
  postMessage(answer, [answer.buffer]);
}

onmessage = async ({ data }) => {
  if (data.module) {
    self.world = data.world;
    await init({ module_or_path: data.module });
    self.world = null;
    ready = true;
    early.forEach(reply);
  } else if (ready) {
    reply(data);
  } else {
    early.push(data);
  }
};
