import { spawn, type ChildProcess } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

// eslint-disable-next-line @typescript-eslint/no-var-requires
const { prepareFixtures, scratchEnv } = require("../prepare-fixtures.cjs") as {
  prepareFixtures: (name: string) => string;
  scratchEnv: (name: string) => Record<string, string>;
};

const REPO_ROOT = path.join(__dirname, "..", "..");
const BINARY = path.join(
  process.env.CARGO_TARGET_DIR ?? path.join(REPO_ROOT, "target"),
  "debug",
  process.platform === "win32" ? "alix.exe" : "alix",
);

export const PIXEL_PNG = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGNgYGBgAAAABQABXvMqOgAAAABJRU5ErkJggg==",
  "base64",
);

export function writePictureWorkspace(decks: string): void {
  const workspace = path.join(decks, "gallery");
  fs.mkdirSync(path.join(workspace, "decks"), { recursive: true });
  fs.mkdirSync(path.join(workspace, "assets"), { recursive: true });
  fs.writeFileSync(path.join(workspace, "alix.toml"), 'title = "Gallery"\n');
  fs.writeFileSync(path.join(workspace, "assets", "icon.png"), PIXEL_PNG);
  fs.writeFileSync(path.join(workspace, "pixel.png"), PIXEL_PNG);
  fs.writeFileSync(path.join(workspace, "second.png"), PIXEL_PNG);
  fs.writeFileSync(
    path.join(workspace, "decks", "pictures.md"),
    '---\nid: "deck-0000000000000000000000000p"\n---\n\n' +
      "## Which colour is the pixel?\n![a pixel](pixel.png)\n\n---\nBlack\n<!-- id: card-pix1 -->\n\n" +
      "## Which pixel is this?\n![another pixel](second.png)\n\n---\nThe second one\n<!-- id: card-pix2 -->\n",
  );
}

export class RestartableServer {
  private child: ChildProcess | null = null;
  readonly baseURL: string;
  readonly decks: string;

  constructor(
    readonly name: string,
    readonly port: number,
  ) {
    this.baseURL = `http://127.0.0.1:${port}`;
    this.decks = prepareFixtures(name);
  }

  async start(): Promise<void> {
    const child = spawn(BINARY, ["--port", String(this.port), "--local", "profile", this.name], {
      cwd: REPO_ROOT,
      env: { ...process.env, ...scratchEnv(this.name) },
      stdio: ["ignore", "ignore", "pipe"],
    });
    this.child = child;
    let stderr = "";
    child.stderr?.on("data", (chunk) => {
      stderr += chunk;
    });
    const exited = new Promise<never>((_, reject) =>
      child.once("exit", (code) => reject(new Error(`${this.name} exited with ${code}: ${stderr}`))),
    );
    await Promise.race([this.untilHealthy(), exited]);
  }

  async stop(): Promise<void> {
    const child = this.child;
    if (!child || child.exitCode !== null) return;
    const exited = new Promise<void>((resolve) => child.once("exit", () => resolve()));
    child.kill("SIGTERM");
    await exited;
    this.child = null;
  }

  async restart(): Promise<void> {
    await this.stop();
    await this.start();
  }

  private async untilHealthy(): Promise<void> {
    for (;;) {
      try {
        const response = await fetch(`${this.baseURL}/health`);
        if (response.ok) return;
      } catch {
        // not listening yet
      }
      await new Promise((resolve) => setTimeout(resolve, 50));
    }
  }
}
