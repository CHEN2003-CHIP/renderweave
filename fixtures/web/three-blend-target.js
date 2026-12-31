function setupThreeBench(THREE, canvas, width, height) {
  const renderer = new THREE.WebGLRenderer({ canvas, antialias: false, alpha: false, depth: false, stencil: false });
  renderer.setPixelRatio(1);
  renderer.setSize(width, height, false);

  const camera = new THREE.PerspectiveCamera(50, width / height, 0.1, 100);
  camera.position.z = 3.2;
  const scene = new THREE.Scene();

  const geometry = new THREE.BufferGeometry();
  geometry.setAttribute('position', new THREE.BufferAttribute(new Float32Array([
    -1, -1, 0, 1, -1, 0, 1, 1, 0,
    -1, -1, 0, 1, 1, 0, -1, 1, 0,
  ]), 3));
  geometry.setAttribute('normal', new THREE.BufferAttribute(new Float32Array([
    0,0,1, 0,0,1, 0,0,1,
    0,0,1, 0,0,1, 0,0,1,
  ]), 3));

  const colors = [0xff4d2e, 0x23c9c6, 0xf5c542, 0x7657f6, 0x4cd964, 0xff6fb5];
  const meshes = [];
  for (let index = 0; index < 12; index++) {
    const material = new THREE.MeshStandardMaterial({
      color: colors[index % colors.length],
      opacity: 0.28 + (index % 4) * 0.12,
      transparent: true,
      depthTest: false,
      depthWrite: false,
      blending: index % 3 === 0 ? THREE.AdditiveBlending : THREE.NormalBlending,
      roughness: 0.38,
      metalness: 0.18,
    });
    const mesh = new THREE.Mesh(geometry, material);
    const column = index % 4;
    const row = Math.floor(index / 4);
    mesh.userData.baseY = (row - 1) * 0.68;
    mesh.position.set((column - 1.5) * 0.72, mesh.userData.baseY, -index * 0.02);
    mesh.scale.set(0.46, 0.31, 1);
    mesh.renderOrder = index;
    meshes.push(mesh);
    scene.add(mesh);
  }
  scene.add(new THREE.AmbientLight(0xffffff, 0.35));
  const light = new THREE.DirectionalLight(0xffffff, 2.0);
  light.position.set(1.2, 1.5, 2.4);
  scene.add(light);

  const target = new THREE.WebGLRenderTarget(width, height, {
    minFilter: THREE.NearestFilter,
    magFilter: THREE.NearestFilter,
    format: THREE.RGBAFormat,
    type: THREE.UnsignedByteType,
    depthBuffer: false,
    stencilBuffer: false,
  });
  target.texture.generateMipmaps = false;

  const presentGeometry = new THREE.BufferGeometry();
  presentGeometry.setAttribute('position', new THREE.BufferAttribute(new Float32Array([
    -1,-1,0, 3,-1,0, -1,3,0,
  ]), 3));
  presentGeometry.setAttribute('uv', new THREE.BufferAttribute(new Float32Array([
    0,0, 2,0, 0,2,
  ]), 2));
  const present = new THREE.Mesh(
    presentGeometry,
    new THREE.MeshBasicMaterial({ map: target.texture, depthTest: false, depthWrite: false }),
  );
  const presentScene = new THREE.Scene();
  presentScene.add(present);
  const orthographic = new THREE.OrthographicCamera(-1, 1, 1, -1, 0, 1);

  const renderAt = seconds => {
    for (let index = 0; index < meshes.length; index++) {
      const mesh = meshes[index];
      mesh.rotation.z = Math.sin(seconds * 1.7 + index * 0.31) * 0.24;
      mesh.position.y = mesh.userData.baseY + Math.sin(seconds * 1.1 + index) * 0.035;
    }
    renderer.setRenderTarget(target);
    renderer.setClearColor(0x14243a, 1);
    renderer.clear();
    renderer.render(scene, camera);
    renderer.setRenderTarget(null);
    renderer.setClearColor(0x08121c, 1);
    renderer.clear();
    renderer.render(presentScene, orthographic);
    const gl = renderer.getContext();
    const error = gl.getError();
    if (error !== gl.NO_ERROR) throw new Error('transparent render-target frame set a WebGL error ' + error);
  };
  renderAt.gl = renderer.getContext();
  return renderAt;
}
