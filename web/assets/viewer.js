import * as THREE from 'three';
import { OrbitControls } from 'three/addons/controls/OrbitControls.js';
import { RoomEnvironment } from 'three/addons/environments/RoomEnvironment.js';
import { GLTFLoader } from 'three/addons/loaders/GLTFLoader.js';
import { OBJLoader } from 'three/addons/loaders/OBJLoader.js';
import { MTLLoader } from 'three/addons/loaders/MTLLoader.js';

const IMAGE_EXTS = new Set(['jpg', 'jpeg', 'png', 'webp']);
const MODEL_EXTS = ['gltf', 'glb', 'obj'];

function extOf(path = '') {
  const idx = path.lastIndexOf('.');
  return idx >= 0 ? path.slice(idx + 1).toLowerCase() : '';
}

/**
 * Decide whether a local asset can be previewed live in the browser.
 * Returns 'texture' | 'model' | null.
 */
export function previewKindFor(detail) {
  const files = detail?.files || [];
  if (detail?.kind === 'texture') {
    const imageFiles = files.filter((f) => IMAGE_EXTS.has(extOf(f.rel_path)));
    return imageFiles.length ? 'texture' : null;
  }
  if (detail?.kind === 'model') {
    return files.some((f) => MODEL_EXTS.includes(extOf(f.rel_path))) ? 'model' : null;
  }
  return null;
}

export async function mountPreview(container, detail) {
  const kind = previewKindFor(detail);
  if (!kind) {
    throw new Error('该资产格式暂不支持浏览器实时预览');
  }

  let disposed = false;
  let raf = 0;
  let renderer;
  let envRT = null;
  let controls;
  let ro;
  let scene;
  let camera;
  let wantAutoRotate = true;
  let wireframe = false;
  const disposables = new Set();

  const cleanup = () => {
    if (disposed) return;
    disposed = true;
    if (raf) cancelAnimationFrame(raf);
    try { ro?.disconnect(); } catch { /* ignore */ }
    try { controls?.dispose(); } catch { /* ignore */ }
    if (scene) {
      const seenTextures = new Set();
      const disposeMaterial = (mat) => {
        if (!mat) return;
        for (const key of Object.keys(mat)) {
          const value = mat[key];
          if (value && value.isTexture && !seenTextures.has(value)) {
            seenTextures.add(value);
            value.dispose();
          }
        }
        mat.dispose?.();
      };
      scene.traverse((obj) => {
        if (obj.geometry) obj.geometry.dispose();
        if (obj.material) {
          if (Array.isArray(obj.material)) obj.material.forEach(disposeMaterial);
          else disposeMaterial(obj.material);
        }
      });
    }
    for (const item of disposables) {
      try { item.dispose?.(); } catch { /* ignore */ }
    }
    try { envRT?.dispose(); } catch { /* ignore */ }
    try { controls?.dispose(); } catch { /* ignore */ }
    if (renderer) {
      try { renderer.dispose(); } catch { /* ignore */ }
      try { renderer.forceContextLoss?.(); } catch { /* ignore */ }
      renderer.domElement?.remove();
    }
  };

  try {
    renderer = new THREE.WebGLRenderer({
      antialias: true,
      alpha: true,
      powerPreference: 'high-performance',
    });
    renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 2));
    renderer.outputColorSpace = THREE.SRGBColorSpace;
    renderer.toneMapping = THREE.ACESFilmicToneMapping;
    renderer.toneMappingExposure = 1.08;
    renderer.domElement.style.cssText = 'display:block;width:100%;height:100%;outline:none;touch-action:none;';
    container.appendChild(renderer.domElement);

    scene = new THREE.Scene();
    scene.userData.maxAnisotropy = Math.min(8, renderer.capabilities.getMaxAnisotropy());
    camera = new THREE.PerspectiveCamera(36, 1, 0.01, 200);
    camera.position.set(0, 0.15, 4.0);

    const pmrem = new THREE.PMREMGenerator(renderer);
    const room = new RoomEnvironment();
    envRT = pmrem.fromScene(room, 0.04);
    scene.environment = envRT.texture;
    room.dispose?.();
    pmrem.dispose();

    const keyLight = new THREE.DirectionalLight(0xfff1dd, 2.0);
    keyLight.position.set(3.5, 5, 4);
    scene.add(keyLight);
    const rimLight = new THREE.DirectionalLight(0x8bb8ff, 0.75);
    rimLight.position.set(-4, 2.5, -3);
    scene.add(rimLight);
    const ambient = new THREE.AmbientLight(0xffffff, 0.18);
    scene.add(ambient);

    controls = new OrbitControls(camera, renderer.domElement);
    controls.enableDamping = true;
    controls.dampingFactor = 0.075;
    controls.enablePan = false;
    controls.rotateSpeed = 0.72;
    controls.zoomSpeed = 0.8;
    controls.minDistance = 2.1;
    controls.maxDistance = 8.5;
    controls.target.set(0, 0, 0);
    controls.autoRotate = true;
    controls.autoRotateSpeed = 1.2;
    controls.addEventListener('start', () => { controls.autoRotate = false; });
    controls.addEventListener('end', () => { controls.autoRotate = wantAutoRotate; });
    controls.update();

    const resize = () => {
      const width = container.clientWidth || 1;
      const height = container.clientHeight || 1;
      renderer.setSize(width, height, false);
      camera.aspect = width / height;
      camera.updateProjectionMatrix();
    };
    ro = new ResizeObserver(resize);
    ro.observe(container);
    resize();

    const applyWireframe = (enabled) => {
      scene.traverse((obj) => {
        if (!obj.isMesh || !obj.material) return;
        const mats = Array.isArray(obj.material) ? obj.material : [obj.material];
        mats.forEach((mat) => {
          if ('wireframe' in mat) mat.wireframe = enabled;
        });
      });
    };

    if (kind === 'texture') {
      await buildTextureSphere(detail, scene, renderer, camera, controls, disposables);
    } else {
      await buildModelScene(detail, scene, camera, controls, disposables);
    }

    if (disposed) {
      cleanup();
      throw new Error('预览已关闭');
    }

    const tick = () => {
      if (disposed) return;
      raf = requestAnimationFrame(tick);
      controls.update();
      renderer.render(scene, camera);
    };
    raf = requestAnimationFrame(tick);

    return {
      kind,
      setAutoRotate(enabled) {
        wantAutoRotate = Boolean(enabled);
        controls.autoRotate = wantAutoRotate;
      },
      setWireframe(enabled) {
        wireframe = Boolean(enabled);
        applyWireframe(wireframe);
      },
      resetView() {
        if (kind === 'texture') camera.position.set(0, 0.15, 4.0);
        else camera.position.set(0, 0.25, 4.25);
        controls.target.set(0, 0, 0);
        controls.update();
      },
      dispose: cleanup,
    };
  } catch (err) {
    cleanup();
    throw err;
  }
}

async function buildTextureSphere(detail, scene, renderer, camera, controls, disposables) {
  const files = detail.files || [];
  const byGroup = new Map();
  for (const file of files) {
    if (!IMAGE_EXTS.has(extOf(file.rel_path))) continue;
    const key = String(file.group || '').toLowerCase();
    if (!byGroup.has(key)) byGroup.set(key, file);
  }
  const pick = (...names) => {
    for (const name of names) {
      if (byGroup.has(name)) return byGroup.get(name);
    }
    return null;
  };

  const diffuseFile = pick('diffuse', 'diff', 'albedo', 'color', 'basecolor');
  const normalGl = pick('nor_gl');
  const normalDx = normalGl ? null : pick('nor_dx');
  const normalFile = normalGl || normalDx;
  const armFile = pick('arm');
  const roughFile = armFile ? null : pick('rough', 'roughness');
  const metalFile = armFile ? null : pick('metal', 'metalness');
  const aoFile = armFile ? null : pick('ao', 'occlusion');
  const dispFile = pick('displacement', 'disp', 'height');

  if (!diffuseFile && !normalFile && !armFile && !roughFile && !metalFile) {
    throw new Error('本地文件中没有可用于材质球预览的贴图');
  }

  const maxAniso = Math.min(8, renderer.capabilities.getMaxAnisotropy());
  const loader = new THREE.TextureLoader();

  const loadTexture = async (file, { srgb = false } = {}) => {
    if (!file) return null;
    try {
      const tex = await loader.loadAsync(file.url);
      tex.colorSpace = srgb ? THREE.SRGBColorSpace : THREE.NoColorSpace;
      tex.wrapS = THREE.RepeatWrapping;
      tex.wrapT = THREE.RepeatWrapping;
      tex.repeat.set(2, 2);
      tex.anisotropy = maxAniso;
      disposables.add(tex);
      return tex;
    } catch (err) {
      console.warn('贴图加载失败：', file.rel_path, err);
      return null;
    }
  };

  const [diffuseTex, normalTex, armTex, roughTex, metalTex, aoTex, dispTex] = await Promise.all([
    loadTexture(diffuseFile, { srgb: true }),
    loadTexture(normalFile, { srgb: false }),
    loadTexture(armFile, { srgb: false }),
    loadTexture(roughFile, { srgb: false }),
    loadTexture(metalFile, { srgb: false }),
    loadTexture(aoFile, { srgb: false }),
    loadTexture(dispFile, { srgb: false }),
  ]);

  const material = new THREE.MeshStandardMaterial({
    color: 0xffffff,
    roughness: 0.55,
    metalness: 0.0,
    envMapIntensity: 1.1,
  });

  if (diffuseTex) material.map = diffuseTex;
  if (normalTex) {
    material.normalMap = normalTex;
    material.normalScale.set(1, 1);
    if (normalDx && !normalGl) material.normalScale.set(1, -1);
  }
  if (armTex) {
    material.aoMap = armTex;
    material.roughnessMap = armTex;
    material.metalnessMap = armTex;
    material.aoMapIntensity = 1.0;
    material.roughness = 1.0;
    material.metalness = 1.0;
  } else {
    if (roughTex) {
      material.roughnessMap = roughTex;
      material.roughness = 1.0;
    }
    if (metalTex) {
      material.metalnessMap = metalTex;
      material.metalness = 1.0;
    }
    if (aoTex) {
      material.aoMap = aoTex;
      material.aoMapIntensity = 1.0;
    }
  }
  if (dispTex) {
    material.displacementMap = dispTex;
    material.displacementScale = 0.035;
    material.displacementBias = -0.0175;
  }

  const geometry = new THREE.SphereGeometry(1, 160, 120);
  disposables.add(geometry);
  disposables.add(material);
  const sphere = new THREE.Mesh(geometry, material);
  sphere.rotation.y = -0.45;
  scene.add(sphere);

  camera.position.set(0, 0.15, 4.0);
  controls.target.set(0, 0, 0);
  controls.minDistance = 2.2;
  controls.maxDistance = 7.5;
  controls.update();
}

async function buildModelScene(detail, scene, camera, controls, disposables) {
  const files = detail.files || [];
  const modelFile = files.find((f) => extOf(f.rel_path) === 'gltf')
    || files.find((f) => extOf(f.rel_path) === 'glb')
    || files.find((f) => extOf(f.rel_path) === 'obj');
  if (!modelFile) {
    throw new Error('本地文件中没有 glTF / GLB / OBJ 模型，无法实时预览');
  }

  let model;
  const ext = extOf(modelFile.rel_path);
  if (ext === 'obj') {
    model = await loadObjModel(modelFile, files);
  } else {
    const loader = new GLTFLoader();
    let gltf;
    try {
      gltf = await loader.loadAsync(modelFile.url);
    } catch (err) {
      console.warn('glTF 加载失败：', err);
      throw new Error('glTF 模型解析失败，可能缺少依赖文件或贴图');
    }
    model = gltf.scene || gltf.scenes?.[0];
  }
  if (!model) throw new Error('模型文件中没有可显示的网格');

  model.updateMatrixWorld(true);
  const box = new THREE.Box3().setFromObject(model);
  if (box.isEmpty()) throw new Error('模型文件中没有可显示的网格');
  const size = box.getSize(new THREE.Vector3());
  const center = box.getCenter(new THREE.Vector3());
  const maxDim = Math.max(size.x, size.y, size.z) || 1;
  const scale = 2.25 / maxDim;

  model.scale.multiplyScalar(scale);
  model.position.copy(center).multiplyScalar(-scale);
  model.updateMatrixWorld(true);

  const maxAniso = scene.userData?.maxAnisotropy || 8;
  model.traverse((obj) => {
    if (!obj.isMesh) return;
    const mats = Array.isArray(obj.material) ? obj.material : [obj.material];
    mats.forEach((mat) => {
      if (!mat) return;
      if ('envMapIntensity' in mat) mat.envMapIntensity = 1.05;
      if (mat.map) mat.map.anisotropy = maxAniso;
      if (mat.normalMap) mat.normalMap.anisotropy = maxAniso;
      if (mat.roughnessMap) mat.roughnessMap.anisotropy = maxAniso;
    });
  });

  scene.add(model);
  camera.position.set(0, 0.25, 4.25);
  controls.target.set(0, 0, 0);
  controls.minDistance = 1.8;
  controls.maxDistance = 9.5;
  controls.update();
}

async function loadObjModel(modelFile, files) {
  const objUrl = modelFile.url;
  const baseUrl = objUrl.slice(0, objUrl.lastIndexOf('/') + 1);
  const mtlFile = files.find((f) => extOf(f.rel_path) === 'mtl' && f.url.startsWith(baseUrl))
    || files.find((f) => extOf(f.rel_path) === 'mtl');

  const objLoader = new OBJLoader();
  if (mtlFile) {
    try {
      const mtlLoader = new MTLLoader();
      mtlLoader.setPath('');
      mtlLoader.setResourcePath(baseUrl);
      const creator = await mtlLoader.loadAsync(mtlFile.url);
      creator.preload();
      objLoader.setMaterials(creator);
    } catch (err) {
      console.warn('MTL 材质加载失败，将仅预览 OBJ 几何体：', err);
    }
  }

  let group;
  try {
    group = await objLoader.loadAsync(objUrl);
  } catch (err) {
    console.warn('OBJ 加载失败：', err);
    throw new Error('OBJ 模型解析失败，可能缺少依赖文件或文件已损坏');
  }

  // Convert MTL Phong materials to physically based standard materials so that
  // the shared PMREM environment, roughness / metalness maps and wireframe
  // toggles behave consistently with glTF models.
  const convertedCache = new Map();
  group.traverse((obj) => {
    if (!obj.isMesh || !obj.material) return;
    const mats = Array.isArray(obj.material) ? obj.material : [obj.material];
    const next = mats.map((mat) => {
      const hit = convertedCache.get(mat);
      if (hit) return hit;
      const standard = objMaterialToStandard(mat);
      convertedCache.set(mat, standard);
      return standard;
    });
    obj.material = Array.isArray(obj.material) ? next : next[0];
  });
  return group;
}

function objMaterialToStandard(src) {
  const old = src || {};
  const nameOf = (tex) => {
    const raw = tex?.name || tex?.image?.currentSrc || tex?.image?.src || tex?.source?.data?.src || '';
    try { return decodeURIComponent(String(raw)).toLowerCase(); } catch { return String(raw).toLowerCase(); }
  };
  const standard = new THREE.MeshStandardMaterial({
    color: old.color ? old.color.clone() : new THREE.Color(0xffffff),
    roughness: 0.72,
    metalness: 0.0,
    side: THREE.DoubleSide,
    transparent: Boolean(old.transparent),
    opacity: old.opacity ?? 1,
    alphaTest: old.alphaTest || 0,
  });

  if (old.map) {
    old.map.colorSpace = THREE.SRGBColorSpace;
    standard.map = old.map;
  }
  if (old.normalMap) {
    old.normalMap.colorSpace = THREE.NoColorSpace;
    standard.normalMap = old.normalMap;
    standard.normalScale.set(1, 1);
  }
  if (old.bumpMap) {
    const bumpName = nameOf(old.bumpMap);
    if (/normalgl|normal_gl|nor_gl|normal[-_]opengl/.test(bumpName)) {
      old.bumpMap.colorSpace = THREE.NoColorSpace;
      standard.normalMap = old.bumpMap;
      standard.normalScale.set(1, 1);
    } else if (/normaldx|normal_dx|nor_dx|normal[-_]directx/.test(bumpName)) {
      old.bumpMap.colorSpace = THREE.NoColorSpace;
      standard.normalMap = old.bumpMap;
      standard.normalScale.set(1, -1);
    } else {
      standard.bumpMap = old.bumpMap;
      standard.bumpScale = old.bumpScale ?? 1;
    }
  }
  const specTex = old.specularMap;
  if (specTex) {
    const specName = nameOf(specTex);
    specTex.colorSpace = THREE.NoColorSpace;
    if (/rough|gloss/.test(specName)) {
      standard.roughnessMap = specTex;
      standard.roughness = 1.0;
      standard.metalness = 0.0;
    } else if (/metal/.test(specName)) {
      standard.metalnessMap = specTex;
      standard.metalness = 1.0;
    }
  }
  if (old.aoMap) {
    old.aoMap.colorSpace = THREE.NoColorSpace;
    standard.aoMap = old.aoMap;
    standard.aoMapIntensity = 1.0;
  }
  if (old.emissiveMap) {
    old.emissiveMap.colorSpace = THREE.SRGBColorSpace;
    standard.emissiveMap = old.emissiveMap;
    standard.emissive = old.emissive ? old.emissive.clone() : new THREE.Color(0xffffff);
  }
  if (old.alphaMap) {
    standard.alphaMap = old.alphaMap;
    if (standard.map && !standard.alphaTest) standard.transparent = true;
  }
  if (old.name) standard.name = old.name;
  old.dispose?.();
  return standard;
}