function setupThreeBench(THREE, canvas, width, height) {
  const renderer = new THREE.WebGLRenderer({ canvas, antialias: false, alpha: false, depth: true, stencil: false });
  renderer.setPixelRatio(1);
  renderer.setSize(width, height, false);
  renderer.setClearColor(0x08121c, 1);

  const scene = new THREE.Scene();
  const camera = new THREE.PerspectiveCamera(55, width / height, 0.1, 20);
  camera.position.z = 3.2;

  const geometry = new THREE.BufferGeometry();
  geometry.setAttribute('position', new THREE.BufferAttribute(new Float32Array([
    -0.92, -0.92, 0, 0.92, -0.92, 0, 0, 0.92, 0,
  ]), 3));
  geometry.setAttribute('uv', new THREE.BufferAttribute(new Float32Array([
    0, 0, 1, 0, 0, 1,
  ]), 2));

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

  const material = new THREE.MeshBasicMaterial({ map: texture, depthTest: true, depthWrite: true });
  const layers = [];
  for (let index = 0; index < 8; index++) {
    const mesh = new THREE.Mesh(geometry, material);
    mesh.scale.setScalar(0.62 + (index % 4) * 0.05);
    scene.add(mesh);
    layers.push(mesh);
  }

  const renderAt = seconds => {
    for (let index = 0; index < layers.length; index++) {
      const rate = 0.7 + index * 0.13;
      layers[index].position.x = Math.sin(seconds * rate + index * 0.8) * 0.62;
      layers[index].position.y = Math.cos(seconds * (rate + 0.2) + index * 0.55) * 0.34;
      layers[index].position.z = -1.1 + index * 0.28 + Math.sin(seconds * 1.3 + index) * 0.08;
      layers[index].rotation.z = Math.sin(seconds * (1.1 + index * 0.07) + index * 0.4) * 0.3;
    }
    renderer.render(scene, camera);
  };
  renderAt.gl = renderer.getContext();
  return renderAt;
}
