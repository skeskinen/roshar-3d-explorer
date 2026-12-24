// Open the page that build.py made in a headless Chromium, and take a picture of it:
//
//     node tools/web/check.js tmp/web.png "open=places/kholinar" [--webgpu]
//
// Needs Playwright. Draws in software, with WebGL2 unless WebGPU is asked for. Fails if the page reports
// an error; WebGPU finds mistakes in shaders that nothing else does. Its pictures are too dark here, because
// SwiftShader does not convert colours when it resolves to a canvas.
const { chromium } = require("playwright");
const fs = require("fs");
const http = require("http");
const path = require("path");

const [out, hash = ""] = process.argv.slice(2).filter((a) => !a.startsWith("--"));
const webgpu = process.argv.includes("--webgpu");
const root = path.join(__dirname, "../../world/build/web");
const types = { ".html": "text/html", ".js": "text/javascript", ".wasm": "application/wasm" };

const server = http.createServer((request, response) => {
  const file = path.join(root, request.url === "/" ? "index.html" : path.basename(request.url));
  if (!fs.existsSync(file)) return response.writeHead(404).end();
  response.writeHead(200, { "content-type": types[path.extname(file)] ?? "application/octet-stream" });
  fs.createReadStream(file).pipe(response);
});

server.listen(0, "localhost", async () => {
  const args = webgpu
    ? ["--enable-unsafe-webgpu", "--enable-features=Vulkan", "--use-webgpu-adapter=swiftshader",
        "--use-vulkan=swiftshader", "--use-angle=vulkan"]
    : ["--use-angle=swiftshader", "--enable-unsafe-swiftshader", "--disable-features=WebGPU"];
  const browser = await chromium.launch({ args });
  const page = await browser.newPage({ viewport: { width: 960, height: 540 } });
  let failed = false;
  page.on("console", (message) => {
    const text = message.text();
    const wrong = message.type() === "error" || /parsing WGSL|is invalid|Invalid /.test(text);
    failed ||= wrong;
    if (wrong || text.includes("GPU ")) if (!text.includes("GL Driver")) console.log(text);
  });
  page.on("pageerror", (error) => {
    failed = true;
    console.log(String(error));
  });
  await page.goto(`http://localhost:${server.address().port}/#${hash}`);
  await page.waitForSelector("#notice", { state: "detached", timeout: 120000 }).catch(() => {
    failed = true;
    console.log("The explorer did not start in two minutes.");
  });
  await page.waitForTimeout(20000);
  if (out) await page.screenshot({ path: out, timeout: 120000 });
  await browser.close();
  console.log(failed ? "FAILED" : "OK");
  process.exit(failed ? 1 : 0);
});
