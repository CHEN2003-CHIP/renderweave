// WebGL-only bridge probe. Two deferred transparent draws establish different FBO
// depths; a following CPU-admitted opaque draw must observe the GPU depth writeback.
function setupThreeBench(_THREE, canvas, width, height) {
  const gl = canvas.getContext('webgl');
  const compile = (type, source) => {
    const shader = gl.createShader(type);
    gl.shaderSource(shader, source);
    gl.compileShader(shader);
    if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) {
      throw new Error(gl.getShaderInfoLog(shader));
    }
    return shader;
  };
  const link = (vertexSource, fragmentSource, bindings) => {
    const program = gl.createProgram();
    gl.attachShader(program, compile(gl.VERTEX_SHADER, vertexSource));
    gl.attachShader(program, compile(gl.FRAGMENT_SHADER, fragmentSource));
    for (const [location, name] of bindings) gl.bindAttribLocation(program, location, name);
    gl.linkProgram(program);
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
      throw new Error(gl.getProgramInfoLog(program));
    }
    return program;
  };

  const color = link(`precision highp float;
    attribute vec3 position;
    void main() { gl_Position = vec4(position, 1.0); }`, `precision highp float;
    uniform vec4 tint;
    void main() { gl_FragColor = tint; }`, [[0, 'position']]);
  const present = link(`precision highp float;
    attribute vec2 position;
    varying vec4 vTexCoord;
    void main() {
      gl_Position = vec4(position, 0.0, 1.0);
      vTexCoord = vec4(position * 0.5 + 0.5, 0.0, 1.0);
    }`, `precision highp float;
    uniform sampler2D mapTexture;
    varying vec4 vTexCoord;
    void main() {
      gl_FragColor = texture2D(mapTexture, vTexCoord.xy);
    }`, [[0, 'position']]);

  const colorBuffer = gl.createBuffer();
  gl.bindBuffer(gl.ARRAY_BUFFER, colorBuffer);
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([
    -1,0,-0.6, 1,0,-0.6, -1,1,-0.6, 1,0,-0.6, 1,1,-0.6, -1,1,-0.6,
    -1,-1,-0.2, 1,-1,-0.2, -1,0,-0.2, 1,-1,-0.2, 1,0,-0.2, -1,0,-0.2,
  ]), gl.STATIC_DRAW);
  const testBuffer = gl.createBuffer();
  gl.bindBuffer(gl.ARRAY_BUFFER, testBuffer);
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([
    -1,-1,-0.4, 1,-1,-0.4, -1,1,-0.4, 1,-1,-0.4, 1,1,-0.4, -1,1,-0.4,
  ]), gl.STATIC_DRAW);
  const presentPositions = gl.createBuffer();
  gl.bindBuffer(gl.ARRAY_BUFFER, presentPositions);
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([
    -1,-1, 3,-1, -1,3,
  ]), gl.STATIC_DRAW);

  const targetTexture = gl.createTexture();
  gl.bindTexture(gl.TEXTURE_2D, targetTexture);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
  gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, width, height, 0, gl.RGBA, gl.UNSIGNED_BYTE, null);
  const target = gl.createFramebuffer();
  gl.bindFramebuffer(gl.FRAMEBUFFER, target);
  gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, targetTexture, 0);
  const depth = gl.createRenderbuffer();
  gl.bindRenderbuffer(gl.RENDERBUFFER, depth);
  gl.renderbufferStorage(gl.RENDERBUFFER, gl.DEPTH_COMPONENT16, width, height);
  gl.framebufferRenderbuffer(gl.FRAMEBUFFER, gl.DEPTH_ATTACHMENT, gl.RENDERBUFFER, depth);
  if (gl.checkFramebufferStatus(gl.FRAMEBUFFER) !== gl.FRAMEBUFFER_COMPLETE) {
    throw new Error('depth render target incomplete');
  }

  const renderAt = seconds => {
    gl.bindFramebuffer(gl.FRAMEBUFFER, target);
    gl.viewport(0, 0, width, height);
    gl.disable(gl.SCISSOR_TEST);
    gl.enable(gl.DEPTH_TEST);
    gl.depthFunc(gl.LESS);
    gl.depthMask(true);
    gl.clearColor(0, 0, 0, 1);
    gl.clearDepth(1);
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);

    gl.useProgram(color);
    gl.bindBuffer(gl.ARRAY_BUFFER, colorBuffer);
    gl.enableVertexAttribArray(0);
    gl.vertexAttribPointer(0, 3, gl.FLOAT, false, 0, 0);
    const tint = gl.getUniformLocation(color, 'tint');
    gl.enable(gl.BLEND);
    gl.blendFuncSeparate(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA, gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
    gl.uniform4f(tint, 1, 0, 0, 128 / 255);
    gl.drawArrays(gl.TRIANGLES, 0, 6);
    gl.uniform4f(tint, 0, 0, 1, 128 / 255);
    gl.drawArrays(gl.TRIANGLES, 6, 6);

    gl.disable(gl.BLEND);
    gl.bindBuffer(gl.ARRAY_BUFFER, testBuffer);
    gl.vertexAttribPointer(0, 3, gl.FLOAT, false, 0, 0);
    gl.uniform4f(tint, 1, 0.25 + seconds, 0, 0.75);
    gl.drawArrays(gl.TRIANGLES, 0, 6);

    const top = new Uint8Array(4);
    const bottom = new Uint8Array(4);
    gl.readPixels(Math.floor(width / 2), height - 4, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, top);
    gl.readPixels(Math.floor(width / 2), 4, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, bottom);
    if (Math.abs(top[0] - 128) > 2 || top[1] > 2 || top[2] > 2 || top[3] !== 255) {
      throw new Error('near FBO depth did not preserve the red writer: ' + top.join(','));
    }
    if (bottom[0] < 250 || bottom[1] < 55 || bottom[1] > 90 || bottom[2] > 2) {
      throw new Error('rejected depth did not allow the nearer orange CPU draw: ' + bottom.join(','));
    }

    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    gl.disable(gl.DEPTH_TEST);
    gl.useProgram(present);
    gl.bindBuffer(gl.ARRAY_BUFFER, presentPositions);
    gl.enableVertexAttribArray(0);
    gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, targetTexture);
    gl.uniform1i(gl.getUniformLocation(present, 'mapTexture'), 0);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
    if (gl.getError() !== gl.NO_ERROR) throw new Error('FBO depth continuation set a WebGL error');
  };
  renderAt.gl = gl;
  return renderAt;
}
