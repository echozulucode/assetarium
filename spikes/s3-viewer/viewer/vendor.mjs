// Copies the few three.js modules the viewer needs into ./vendor (git-ignored) so that the
// viewer folder can be served as-is by emu-server and bundled as frontendDist by tauri-shell.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
const here = path.dirname(fileURLToPath(import.meta.url));
const src = path.join(here, 'node_modules', 'three');
const dst = path.join(here, 'vendor', 'three');
const files = [
  'build/three.module.js', 'build/three.core.js',
  'examples/jsm/controls/OrbitControls.js',
  'examples/jsm/loaders/GLTFLoader.js', 'examples/jsm/loaders/FBXLoader.js',
  'examples/jsm/loaders/OBJLoader.js', 'examples/jsm/loaders/MTLLoader.js',
  'examples/jsm/utils/BufferGeometryUtils.js', 'examples/jsm/utils/SkeletonUtils.js',
  'examples/jsm/curves/NURBSCurve.js', 'examples/jsm/curves/NURBSUtils.js',
  'examples/jsm/libs/fflate.module.js',
];
for (const f of files) {
  fs.mkdirSync(path.dirname(path.join(dst, f)), { recursive: true });
  fs.copyFileSync(path.join(src, f), path.join(dst, f));
}
console.log('vendored', files.length, 'files');
