import { readFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { createFromRoot } from "codama";
import { rootNodeFromAnchor } from "@codama/nodes-from-anchor";
import { renderVisitor } from "@codama/renderers-js";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const sdkDir = path.resolve(__dirname, "..");
const idlPath = path.resolve(sdkDir, "../target/idl/assetwright_mandates.json");

// 1. Load the Anchor IDL produced by `anchor build`.
const anchorIdl = JSON.parse(readFileSync(idlPath, "utf8"));

// 2. Convert the Anchor IDL into a Codama tree.
const codama = createFromRoot(rootNodeFromAnchor(anchorIdl));

// 3. Render typed @solana/kit TypeScript client files into `sdk/src/generated/`.
await codama.accept(
  renderVisitor(sdkDir, {
    generatedFolder: "src/generated",
    deleteFolderBeforeRendering: true,
    syncPackageJson: false,
  }),
);

console.log("Generated @solana/kit client into sdk/src/generated");
