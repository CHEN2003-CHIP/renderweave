globalThis.setupRenderWeaveScene = function (gsap) {
  const timeline = gsap.timeline({ paused: true });
  timeline
    .fromTo('.card', { x: -130, y: 55, rotation: -4, opacity: 0 }, { x: 150, y: 0, rotation: 2, opacity: 1, duration: 2.2, ease: 'power2.out' }, 0)
    .fromTo('.orb', { x: -120, y: -20, scale: 0.45 }, { x: 230, y: 210, scale: 1.45, duration: 3, ease: 'none' }, 0)
    .fromTo('.bar:not(.cyan)', { scaleX: 0 }, { scaleX: 1, duration: 2.4, ease: 'power1.inOut' }, 0.15)
    .fromTo('.bar.cyan', { scaleX: 0 }, { scaleX: 1, duration: 2.1, ease: 'power2.out' }, 0.55)
    .fromTo('.badge', { y: 70, opacity: 0 }, { y: 0, opacity: 1, duration: 1.2, ease: 'back.out(1.4)' }, 0.35);
  timeline.seek(0);
  return seconds => timeline.seek(seconds);
};
