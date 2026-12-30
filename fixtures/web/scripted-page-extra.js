globalThis.__scriptOrder.push('external');
globalThis.__readyStates.push(document.readyState);
globalThis.__externalScriptId = document.currentScript.id;
const styled = document.getElementById('box');
styled.style.background = '#f97316';
document.getElementById('label').textContent = 'loaded externally';
