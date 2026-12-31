function setupThreeBench(THREE, canvas, width, height) {
  const renderer = new THREE.WebGLRenderer({ canvas, antialias: false, alpha: false });
  renderer.setPixelRatio(1);
  renderer.setSize(width, height, false);
  renderer.setClearColor(0x08121c, 1);
  renderer.shadowMap.enabled = true;
  renderer.shadowMap.type = THREE.PCFShadowMap;

  const scene = new THREE.Scene();
  const camera = new THREE.PerspectiveCamera(55, width / height, 0.1, 100);
  camera.position.z = 3;

  const makeQuad = (x, y, z, w, h) => {
    const geometry = new THREE.BufferGeometry();
    geometry.setAttribute('position', new THREE.BufferAttribute(new Float32Array([
      x - w, y - h, z, x + w, y - h, z, x + w, y + h, z,
      x - w, y - h, z, x + w, y + h, z, x - w, y + h, z,
    ]), 3));
    geometry.setAttribute('normal', new THREE.BufferAttribute(new Float32Array([
      0,0,1, 0,0,1, 0,0,1, 0,0,1, 0,0,1, 0,0,1,
    ]), 3));
    return geometry;
  };

  const receiver = new THREE.Mesh(makeQuad(0, 0, 0, 1.45, 1.25), new THREE.MeshLambertMaterial({ color: 0x88ccaa }));
  receiver.receiveShadow = true;
  scene.add(receiver);

  const caster = new THREE.Mesh(makeQuad(0.15, 0.1, 0.9, 0.32, 0.32), new THREE.MeshBasicMaterial({ color: 0xffffff }));
  caster.material.shadowSide = THREE.DoubleSide;
  caster.castShadow = true;
  scene.add(caster);

  scene.add(new THREE.AmbientLight(0xffffff, 0.15));
  const light = new THREE.DirectionalLight(0xffffff, 2.5);
  light.position.set(1.4, 1.2, 2.2);
  light.castShadow = true;
  light.shadow.mapSize.set(64, 64);
  light.shadow.camera.near = 0.1;
  light.shadow.camera.far = 10;
  light.shadow.camera.left = -2.5;
  light.shadow.camera.right = 2.5;
  light.shadow.camera.top = 2.5;
  light.shadow.camera.bottom = -2.5;
  scene.add(light);
  scene.add(light.target);

  const renderAt = seconds => {
    caster.position.x = Math.sin(seconds * 1.7) * 0.12;
    renderer.render(scene, camera);
    const error = renderer.getContext().getError();
    if (error !== renderer.getContext().NO_ERROR) throw new Error('WebGL error ' + error);
  };
  renderAt.gl = renderer.getContext();
  return renderAt;
}
