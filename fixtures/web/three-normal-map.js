function setupThreeBench(THREE, canvas, width, height) {
  const renderer = new THREE.WebGLRenderer({ canvas, antialias: false, alpha: false, depth: false, stencil: false });
  renderer.setPixelRatio(1);
  renderer.setSize(width, height, false);
  renderer.setClearColor(0x08121c, 1);

  const scene = new THREE.Scene();
  const camera = new THREE.PerspectiveCamera(55, width / height, 0.1, 100);
  camera.position.z = 2.2;

  const geometry = new THREE.BufferGeometry();
  geometry.setAttribute('position', new THREE.BufferAttribute(new Float32Array([
    -0.92, -0.92, 0, 0.92, -0.92, 0, 0, 0.92, 0,
  ]), 3));
  geometry.setAttribute('uv', new THREE.BufferAttribute(new Float32Array([
    0, 0, 1, 0, 0, 1,
  ]), 2));

  geometry.setAttribute('normal', new THREE.BufferAttribute(new Float32Array([0,0,1, 0,0,1, 0,0,1]), 3));

  const texels = new Uint8Array(64 * 64 * 4);
  for (let y = 0; y < 64; y++) {
    for (let x = 0; x < 64; x++) {
      const offset = (y * 64 + x) * 4;
      const checker = ((x >> 3) ^ (y >> 3)) & 1;
      texels[offset] = checker ? 242 : 22;
      texels[offset + 1] = (x * 4) & 255;
      texels[offset + 2] = checker ? 28 : 220;
      texels[offset + 3] = 255;
    }
  }
  const texture = new THREE.DataTexture(texels, 64, 64, THREE.RGBAFormat);
  texture.minFilter = THREE.NearestFilter;
  texture.magFilter = THREE.NearestFilter;
  texture.generateMipmaps = false;
  texture.needsUpdate = true;

  const material = new THREE.MeshStandardMaterial({ normalMap: texture, roughness: 0.55, metalness: 0.2 });
  const mesh = new THREE.Mesh(geometry, material);
  scene.add(new THREE.AmbientLight(0xffffff, 0.4));
  const light = new THREE.DirectionalLight(0xffffff, 2.0);
  light.position.set(1, 0, 1);
  scene.add(light);
  scene.add(mesh);

  const renderAt = seconds => {
    mesh.rotation.z = Math.sin(seconds * 1.7) * 0.22;
    mesh.position.x = Math.sin(seconds * 2.3) * 0.08;
    mesh.position.y = Math.cos(seconds * 1.3) * 0.05 - 0.04;
    renderer.render(scene, camera);
  };
  renderAt.gl = renderer.getContext();
  renderAt.withoutNormalMap = () => {
    material.normalMap = null;
    material.needsUpdate = true;
  };
  return renderAt;
}
