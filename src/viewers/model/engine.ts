// The WebGL half: renderer, camera, OrbitControls, grid and axes. Renders on demand (controls change,
// clip playing) so an idle viewer costs nothing. The model itself lives in ModelSession.
import * as THREE from "three";
import { OrbitControls } from "three/addons/controls/OrbitControls.js";
import type { PackFile } from "../../api/types";
import type { BindReport } from "./clips";
import { parseModel, type ParseOptions } from "./parsers";
import { type ModelInfo, ModelSession } from "./session";

export interface ViewState {
  azimuth: number;
  polar: number;
  distance: number;
}

export class ModelEngine {
  readonly renderer: THREE.WebGLRenderer;
  readonly scene = new THREE.Scene();
  readonly camera = new THREE.PerspectiveCamera(40, 1, 0.01, 1000);
  readonly controls: OrbitControls;
  readonly session: ModelSession;
  private grid: THREE.GridHelper | null = null;
  private axes: THREE.AxesHelper | null = null;
  private raf = 0;
  private playing = false;
  private clock = new THREE.Clock();
  private disposed = false;
  private home = { target: new THREE.Vector3(), position: new THREE.Vector3() };
  /** Options for the model being loaded (3DS: `viewer.files`, the only texture targets). */
  private parseOpts: ParseOptions = {};
  onChange: () => void = () => {};

  constructor(readonly canvas: HTMLCanvasElement) {
    this.renderer = new THREE.WebGLRenderer({ canvas, antialias: true, alpha: true, preserveDrawingBuffer: false });
    this.renderer.setClearColor(0x0f1114, 1);
    this.scene.add(new THREE.HemisphereLight(0xffffff, 0x556070, 1.6));
    const sun = new THREE.DirectionalLight(0xffffff, 2.2);
    sun.position.set(3, 5, 4);
    this.scene.add(sun);
    this.camera.position.set(0, 1, 3);
    this.controls = new OrbitControls(this.camera, canvas);
    this.controls.enableDamping = false;
    this.controls.addEventListener("change", () => {
      this.render();
      this.onChange();
    });
    this.session = new ModelSession(
      (format, url) => parseModel(format, url, this.parseOpts),
      (root) => this.scene.add(root),
      (root) => this.scene.remove(root),
    );
  }

  resize(w: number, h: number, dpr = Math.min(window.devicePixelRatio || 1, 2)): void {
    this.renderer.setPixelRatio(dpr);
    this.renderer.setSize(Math.max(1, w), Math.max(1, h), false);
    this.camera.aspect = Math.max(1, w) / Math.max(1, h);
    this.camera.updateProjectionMatrix();
    this.render();
  }

  async load(url: string, format: string, files: PackFile[] = []): Promise<ModelInfo> {
    this.pause();
    this.parseOpts = { files };
    const info = await this.session.load(url, format);
    this.fit(info);
    this.setHelpers(info, this.grid !== null || this.pendingGrid, this.axes !== null || this.pendingAxes);
    this.render();
    return info;
  }

  private pendingGrid = false;
  private pendingAxes = false;
  private lastInfo: ModelInfo | null = null;

  private fit(info: ModelInfo): void {
    this.lastInfo = info;
    const r = info.radius;
    const d = (r / Math.sin(THREE.MathUtils.degToRad(this.camera.fov / 2))) * 1.3;
    this.camera.near = d / 200;
    this.camera.far = d * 50;
    this.camera.updateProjectionMatrix();
    const c = new THREE.Vector3(...info.center);
    this.controls.target.copy(c);
    this.camera.position.copy(c).add(new THREE.Vector3(0.6, 0.45, 1).normalize().multiplyScalar(d));
    this.controls.update();
    this.home = { target: c.clone(), position: this.camera.position.clone() };
  }

  resetView(): void {
    this.controls.target.copy(this.home.target);
    this.camera.position.copy(this.home.position);
    this.controls.update();
    this.render();
    this.onChange();
  }

  private setHelpers(info: ModelInfo, grid: boolean, axes: boolean): void {
    this.clearHelpers();
    const size = Math.max(info.size[0], info.size[2], info.radius * 1.2) * 2;
    if (grid) {
      this.grid = new THREE.GridHelper(size, 10, 0x4a5160, 0x2e333c);
      this.grid.position.set(info.center[0], info.center[1] - info.size[1] / 2, info.center[2]);
      this.scene.add(this.grid);
    }
    if (axes) {
      this.axes = new THREE.AxesHelper(info.radius * 0.8);
      this.axes.position.set(info.center[0] - info.size[0] / 2, info.center[1] - info.size[1] / 2, info.center[2] - info.size[2] / 2);
      this.scene.add(this.axes);
    }
  }

  private clearHelpers(): void {
    for (const h of [this.grid, this.axes]) {
      if (!h) continue;
      this.scene.remove(h);
      h.geometry.dispose();
      (h.material as THREE.Material).dispose();
    }
    this.grid = null;
    this.axes = null;
  }

  showGrid(on: boolean): void {
    this.pendingGrid = on;
    if (this.lastInfo && this.session.model) this.setHelpers(this.lastInfo, on, this.axes !== null);
    this.render();
  }

  showAxes(on: boolean): void {
    this.pendingAxes = on;
    if (this.lastInfo && this.session.model) this.setHelpers(this.lastInfo, this.grid !== null, on);
    this.render();
  }

  setWireframe(on: boolean): void {
    this.session.setWireframe(on);
    this.render();
  }

  playOwn(name: string): BindReport | null {
    const r = this.session.playOwn(name);
    if (r) this.play();
    return r;
  }

  async playShared(url: string, format: string, name: string): Promise<BindReport | null> {
    const r = await this.session.playShared(url, format, name);
    if (r) this.play();
    return r;
  }

  stopClip(): void {
    this.pause();
    this.session.stopClip();
    this.render();
  }

  get isPlaying(): boolean {
    return this.playing;
  }

  play(): void {
    if (this.playing || !this.session.mixer || this.disposed) return;
    this.playing = true;
    this.clock.getDelta();
    const tick = () => {
      if (!this.playing || this.disposed) return;
      this.session.mixer?.update(this.clock.getDelta());
      this.render();
      this.onChange();
      this.raf = requestAnimationFrame(tick);
    };
    this.raf = requestAnimationFrame(tick);
  }

  pause(): void {
    this.playing = false;
    cancelAnimationFrame(this.raf);
  }

  /** Set the mixer time directly (selftest and tests). */
  setTime(t: number): void {
    this.session.mixer?.setTime(t);
    this.session.model?.updateMatrixWorld(true);
    this.render();
  }

  get time(): number {
    return this.session.mixer?.time ?? 0;
  }

  view(): ViewState {
    return { azimuth: this.controls.getAzimuthalAngle(), polar: this.controls.getPolarAngle(), distance: this.controls.getDistance() };
  }

  render(): void {
    if (!this.disposed) this.renderer.render(this.scene, this.camera);
  }

  memory(): { geometries: number; textures: number; programs: number } {
    return { geometries: this.renderer.info.memory.geometries, textures: this.renderer.info.memory.textures, programs: this.renderer.info.programs?.length ?? 0 };
  }

  dispose(): void {
    this.pause();
    this.disposed = true;
    this.session.dispose();
    this.clearHelpers();
    this.controls.dispose();
    this.renderer.dispose();
    this.renderer.forceContextLoss();
  }
}
