function setupThreeBench(THREE, canvas, width, height) {
  const renderer = new THREE.WebGLRenderer({ canvas, antialias: false, alpha: false, depth: false, stencil: false });
  renderer.setPixelRatio(1);
  renderer.setSize(width, height, false);
  renderer.setClearColor(0x14243a, 1);

  const scene = new THREE.Scene();
  const camera = new THREE.PerspectiveCamera(50, width / height, 0.1, 100);
  camera.position.z = 3.2;

  const geometry = new THREE.BufferGeometry();
  geometry.setAttribute('position', new THREE.BufferAttribute(new Float32Array([
    -1, -1, 0, 1, -1, 0, 1, 1, 0,
    -1, -1, 0, 1, 1, 0, -1, 1, 0,
  ]), 3));

  const colors = [0xff4d2e, 0x23c9c6, 0xf5c542, 0x7657f6, 0x4cd964, 0xff6fb5];
  const meshes = [];
  for (let index = 0; index < 12; index++) {
    const material = new THREE.MeshBasicMaterial({
      color: colors[index % colors.length],
      opacity: 0.28 + (index % 4) * 0.12,
      transparent: true,
      depthTest: false,
      depthWrite: false,
      blending: index % 3 === 0 ? THREE.AdditiveBlending : THREE.NormalBlending,
    });
    const mesh = new THREE.Mesh(geometry, material);
    const column = index % 4;
    const row = Math.floor(index / 4);
    mesh.position.set((column - 1.5) * 0.72, (row - 1) * 0.68, -index * 0.02);
    mesh.userData.baseY = (row - 1) * 0.68;
    mesh.scale.set(0.46, 0.31, 1);
    mesh.renderOrder = index;
    meshes.push(mesh);
    scene.add(mesh);
  }

  const renderAt = seconds => {
    for (let index = 0; index < meshes.length; index++) {
      const mesh = meshes[index];
      mesh.rotation.z = Math.sin(seconds * 1.7 + index * 0.31) * 0.24;
      mesh.position.y = mesh.userData.baseY + Math.sin(seconds * 1.1 + index) * 0.035;
    }
    renderer.render(scene, camera);
    const gl = renderer.getContext();
    const error = gl.getError();
    if (error !== gl.NO_ERROR) {
      throw new Error('basic transparent frame set a WebGL error ' + error);
    }
  };
  renderAt.gl = renderer.getContext();
  return renderAt;
}
