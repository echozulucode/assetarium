import * as THREE from "three";

/** Free everything an object tree owns on the GPU side: geometries, skeletons, materials and their textures. */
export function disposeObject(root: THREE.Object3D): void {
  root.traverse((o) => {
    const m = o as THREE.Mesh;
    m.geometry?.dispose();
    (o as THREE.SkinnedMesh).skeleton?.dispose();
    const mats = Array.isArray(m.material) ? m.material : m.material ? [m.material] : [];
    for (const mat of mats) {
      for (const v of Object.values(mat)) {
        if (v && (v as THREE.Texture).isTexture) {
          const t = v as THREE.Texture;
          t.dispose();
          (t.image as { close?: () => void } | null)?.close?.();
        }
      }
      mat.dispose();
    }
  });
}
