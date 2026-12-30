// Browser-shaped wrappers over Blitz's DOM/CSSOM. Every state-changing operation
// crosses a host function; this file contains no layout or style-resolution logic.

const __rw_css_name = property => {
    if (typeof property === 'symbol') return '';
    const name = String(property);
    if (name.startsWith('--')) return name;
    if (/^webkit[A-Z]/.test(name)) return '-' + name.replace(/[A-Z]/g, letter => '-' + letter.toLowerCase());
    if (/^moz[A-Z]/.test(name)) return '-' + name.replace(/[A-Z]/g, letter => '-' + letter.toLowerCase());
    return name.replace(/[A-Z]/g, letter => '-' + letter.toLowerCase());
};

const __rw_rect = values => {
    if (!values || values.length < 4) return { x: 0, y: 0, width: 0, height: 0, top: 0, right: 0, bottom: 0, left: 0, toJSON() { return this; } };
    const [x, y, width, height] = values;
    return { x, y, width, height, top: y, left: x, right: x + width, bottom: y + height, toJSON() { return this; } };
};

const __rw_make_inline_style = handle => {
    const read = property => handle < 0 ? '' : __rw_inline_style_value(handle, __rw_css_name(property));
    const api = {
        setProperty(name, value) {
            name = __rw_css_name(name);
            value = value == null ? '' : String(value);
            if (handle >= 0) __rw_set_style_property(handle, name, value);
        },
        getPropertyValue(name) { return read(name) || ''; },
        getPropertyPriority() { return ''; },
        removeProperty(name) {
            name = __rw_css_name(name);
            return handle >= 0 ? (__rw_remove_style_property(handle, name) || '') : '';
        },
        item() { return ''; },
    };
    return new Proxy(api, {
        get(target, property) {
            if (typeof property === 'symbol') return target[property];
            if (property in target) return target[property];
            if (property === 'cssText') return handle >= 0 ? __rw_inline_style_text(handle) : '';
            if (property === 'length') return 0;
            return read(property) || '';
        },
        set(target, property, value) {
            if (typeof property === 'symbol') return false;
            if (property === 'cssText') {
                if (handle < 0) return true;
                for (const existing of __rw_inline_style_text(handle).split(';')) {
                    const colon = existing.indexOf(':');
                    if (colon > 0) target.setProperty(existing.slice(0, colon).trim(), '');
                }
                for (const declaration of String(value).split(';')) {
                    const colon = declaration.indexOf(':');
                    if (colon > 0) target.setProperty(declaration.slice(0, colon).trim(), declaration.slice(colon + 1).trim());
                }
            } else {
                target.setProperty(property, value);
            }
            return true;
        },
        has(target, property) { return typeof property === 'symbol' || property in target || true; },
    });
};

const __rw_make_computed_style = handle => {
    const read = property => handle < 0 ? '' : __rw_computed_style_value(handle, __rw_css_name(property));
    const api = {
        getPropertyValue(name) { return read(name) || ''; },
        getPropertyPriority() { return ''; },
    };
    return new Proxy(api, {
        get(target, property) {
            if (typeof property === 'symbol') return target[property];
            if (property in target) return target[property];
            if (property === 'cssText' || property === 'length') return '';
            return read(property) || '';
        },
        set() { return true; },
    });
};

const __rw_listeners = new Map();
const __rw_listener_key = (handle, event) => `${handle}:${event}`;

class __RWNode {
    constructor(handle, nodeType) {
        Object.defineProperty(this, '__handle', { value: handle, enumerable: false });
        Object.defineProperty(this, '__nodeType', { value: nodeType, enumerable: false });
    }
    get nodeType() { return this.__nodeType; }
    get ownerDocument() { return globalThis.document || null; }
    get parentNode() { return __rw_node(__rw_parent(this.__handle)); }
    get parentElement() { const node = this.parentNode; return node && node.nodeType === 1 ? node : null; }
    get childNodes() { return __rw_child_handles(this.__handle).map(__rw_node); }
    get children() { return this.childNodes.filter(node => node && node.nodeType === 1); }
    get firstChild() { const nodes = __rw_child_handles(this.__handle); return nodes.length ? __rw_node(nodes[0]) : null; }
    get lastChild() { const nodes = __rw_child_handles(this.__handle); return nodes.length ? __rw_node(nodes[nodes.length - 1]) : null; }
    get firstElementChild() { return this.children[0] || null; }
    get lastElementChild() { const nodes = this.children; return nodes[nodes.length - 1] || null; }
    get childElementCount() { return this.children.length; }
    get isConnected() { let node = this; while (node && node.nodeType !== 9) node = node.parentNode; return !!node; }
    get textContent() { return __rw_text_content(this.__handle) || ''; }
    set textContent(value) { __rw_set_text_content(this.__handle, value == null ? '' : String(value)); }
    get nodeValue() { return this.nodeType === 3 ? this.textContent : null; }
    set nodeValue(value) { if (this.nodeType === 3) this.textContent = value; }
    appendChild(child) {
        if (!child || typeof child.__handle !== 'number') throw new TypeError('appendChild expects a Node');
        __rw_append_child(this.__handle, child.__handle);
        return child;
    }
    insertBefore(newNode, referenceNode) {
        if (!newNode || typeof newNode.__handle !== 'number') throw new TypeError('insertBefore expects a Node');
        if (!referenceNode) { __rw_append_child(this.__handle, newNode.__handle); return newNode; }
        __rw_insert_before(referenceNode.__handle, newNode.__handle);
        return newNode;
    }
    removeChild(child) {
        if (!child || typeof child.__handle !== 'number') throw new TypeError('removeChild expects a Node');
        __rw_remove_node(child.__handle);
        return child;
    }
    hasChildNodes() { return __rw_child_handles(this.__handle).length > 0; }
    contains(other) {
        let node = other;
        while (node) { if (node.__handle === this.__handle) return true; node = node.parentNode; }
        return false;
    }
    addEventListener(type, listener) {
        if (typeof listener !== 'function') return;
        const key = __rw_listener_key(this.__handle, String(type));
        const list = __rw_listeners.get(key) || [];
        if (!list.includes(listener)) list.push(listener);
        __rw_listeners.set(key, list);
    }
    removeEventListener(type, listener) {
        const key = __rw_listener_key(this.__handle, String(type));
        const list = __rw_listeners.get(key);
        if (list) __rw_listeners.set(key, list.filter(candidate => candidate !== listener));
    }
    dispatchEvent(event) {
        if (!event) return true;
        const list = (__rw_listeners.get(__rw_listener_key(this.__handle, String(event.type))) || []).slice();
        for (const listener of list) listener.call(this, event);
        return !event.defaultPrevented;
    }
}

class __RWElement extends __RWNode {
    constructor(handle) {
        super(handle, 1);
        this.style = __rw_make_inline_style(handle);
        let classList;
        Object.defineProperty(this, 'classList', {
            enumerable: true,
            get() {
                if (!classList) classList = __rw_make_class_list(handle);
                return classList;
            },
        });
    }
    get tagName() { return (__rw_tag_name(this.__handle) || '').toUpperCase(); }
    get nodeName() { return this.tagName; }
    get localName() { return (__rw_tag_name(this.__handle) || '').toLowerCase(); }
    get id() { return this.getAttribute('id') || ''; }
    set id(value) { this.setAttribute('id', value); }
    get className() { return this.getAttribute('class') || ''; }
    set className(value) { this.setAttribute('class', value); }
    getAttribute(name) {
        const value = __rw_get_attribute(this.__handle, String(name));
        return value && value.length ? value[0] : null;
    }
    setAttribute(name, value) { __rw_set_attribute(this.__handle, String(name), String(value)); }
    removeAttribute(name) { __rw_remove_attribute(this.__handle, String(name)); }
    hasAttribute(name) { const value = __rw_get_attribute(this.__handle, String(name)); return !!(value && value.length); }
    getAttributeNames() {
        const outer = __rw_outer_html(this.__handle) || '';
        const open = outer.match(/^<[^\s>]+([^>]*)>/);
        const names = [];
        if (open) for (const match of open[1].matchAll(/([^\s=]+)(?:=)/g)) names.push(match[1]);
        return names;
    }
    get innerHTML() { return __rw_inner_html(this.__handle) || ''; }
    set innerHTML(value) { __rw_set_inner_html(this.__handle, value == null ? '' : String(value)); }
    get outerHTML() { return __rw_outer_html(this.__handle) || ''; }
    get innerText() { return this.textContent; }
    set innerText(value) { this.textContent = value; }
    getBoundingClientRect() { return __rw_rect(__rw_bounding_rect(this.__handle)); }
    getClientRects() {
        const values = __rw_client_rects(this.__handle) || [];
        const rects = [];
        for (let index = 0; index + 3 < values.length; index += 4) rects.push(__rw_rect(values.slice(index, index + 4)));
        rects.item = index => rects[index] || null;
        return rects;
    }
    get offsetParent() { return __rw_node(__rw_offset_parent(this.__handle)); }
    get offsetLeft() { return (__rw_offset_rect(this.__handle) || [0])[0]; }
    get offsetTop() { return (__rw_offset_rect(this.__handle) || [0, 0])[1]; }
    get offsetWidth() { return (__rw_offset_rect(this.__handle) || [0, 0, 0])[2]; }
    get offsetHeight() { return (__rw_offset_rect(this.__handle) || [0, 0, 0, 0])[3]; }
    get clientWidth() { return (__rw_viewport_metrics(this.__handle) || [0])[0]; }
    get clientHeight() { return (__rw_viewport_metrics(this.__handle) || [0, 0])[1]; }
    get scrollWidth() { return (__rw_viewport_metrics(this.__handle) || [0, 0, 0])[2]; }
    get scrollHeight() { return (__rw_viewport_metrics(this.__handle) || [0, 0, 0, 0])[3]; }
    get scrollTop() { return 0; }
    set scrollTop(_) {}
    get scrollLeft() { return 0; }
    set scrollLeft(_) {}
    matches(selector) { return document.querySelectorAll(selector).some(node => node.__handle === this.__handle); }
    closest(selector) {
        let node = this;
        while (node && node.nodeType === 1) { if (node.matches(selector)) return node; node = node.parentElement; }
        return null;
    }
    querySelector(selector) { return this.querySelectorAll(selector)[0] || null; }
    querySelectorAll(selector) {
        return document.querySelectorAll(selector).filter(node => node !== this && this.contains(node));
    }
    focus() {}
    blur() {}
    click() { this.dispatchEvent({ type: 'click', target: this, currentTarget: this, preventDefault() { this.defaultPrevented = true; }, stopPropagation() {} }); }
}

const __rw_node_cache = new Map();
function __rw_node(handle) {
    if (typeof handle !== 'number' || handle < 0) return null;
    const type = __rw_node_type(handle);
    if (type === 0) return null;
    if (type === 9) return globalThis.document || null;
    let node = __rw_node_cache.get(handle);
    if (!node) {
        node = type === 1 ? new __RWElement(handle) : new __RWNode(handle, type);
        __rw_node_cache.set(handle, node);
    }
    return node;
}

function __rw_make_class_list(handle) {
    const element = __rw_node(handle);
    const tokens = () => (element.getAttribute('class') || '').trim().split(/\s+/).filter(Boolean);
    const write = values => { const unique = Array.from(new Set(values.filter(Boolean))); if (unique.length) element.setAttribute('class', unique.join(' ')); else element.removeAttribute('class'); };
    return {
        get length() { return tokens().length; },
        get value() { return element.getAttribute('class') || ''; },
        set value(value) { element.setAttribute('class', value); },
        item(index) { return tokens()[index] || null; },
        contains(token) { return tokens().includes(String(token)); },
        add(...input) { const values = tokens(); for (const token of input.flatMap(value => String(value).split(/\s+/))) if (token && !values.includes(token)) values.push(token); write(values); },
        remove(...input) { const remove = new Set(input.flatMap(value => String(value).split(/\s+/))); write(tokens().filter(token => !remove.has(token))); },
        toggle(token, force) {
            token = String(token); const present = tokens().includes(token);
            const shouldAdd = force === undefined ? !present : !!force;
            if (shouldAdd && !present) this.add(token); else if (!shouldAdd && present) this.remove(token);
            return shouldAdd;
        },
        replace(oldToken, newToken) {
            const values = tokens(); const index = values.indexOf(String(oldToken));
            if (index < 0) return false; values[index] = String(newToken); write(values); return true;
        },
        toString() { return this.value; },
        [Symbol.iterator]() { return tokens()[Symbol.iterator](); },
    };
}

const __rw_HTML_NS = 'http://www.w3.org/1999/xhtml';
const __rw_empty_handlers = () => ({ addEventListener() {}, removeEventListener() {} });

globalThis.window = globalThis;
globalThis.self = globalThis;
globalThis.innerWidth = __rw_viewport_width();
globalThis.innerHeight = __rw_viewport_height();
globalThis.outerWidth = innerWidth;
globalThis.outerHeight = innerHeight;
globalThis.devicePixelRatio = 1;
globalThis.navigator = { userAgent: 'RenderWeave (headless Rust Web Runtime)', language: 'en-US', languages: ['en-US'], platform: 'RenderWeave', hardwareConcurrency: 1 };
globalThis.location = { href: 'about:blank', protocol: 'about:', host: '', hostname: '', pathname: 'blank', search: '', hash: '' };
globalThis.screen = { width: innerWidth, height: innerHeight, availWidth: innerWidth, availHeight: innerHeight, colorDepth: 24, pixelDepth: 24 };
Object.assign(globalThis, __rw_empty_handlers());
globalThis.matchMedia = query => Object.assign({ matches: false, media: String(query), onchange: null }, __rw_empty_handlers());

globalThis.__rw_console_messages = [];
globalThis.console = {
    log() {}, info() {}, debug() {}, trace() {},
    warn(...args) { __rw_console_messages.push(args.map(String).join(' ')); },
    error(...args) { __rw_console_messages.push(args.map(String).join(' ')); },
};

globalThis.getComputedStyle = target => {
    if (!target || typeof target.__handle !== 'number') return __rw_make_computed_style(-1);
    return __rw_make_computed_style(target.__handle);
};

globalThis.document = {
    nodeType: 9,
    nodeName: '#document',
    ownerDocument: null,
    defaultView: globalThis,
    readyState: 'complete',
    visibilityState: 'visible',
    hidden: false,
    URL: 'about:blank',
    documentURI: 'about:blank',
    compatMode: 'CSS1Compat',
    characterSet: 'UTF-8',
    contentType: 'text/html',
    querySelector(selector) { const handle = __rw_query_selector(String(selector)); return handle < 0 ? null : __rw_node(handle); },
    querySelectorAll(selector) { return __rw_query_selector_all(String(selector)).map(__rw_node).filter(Boolean); },
    getElementById(id) { const handle = __rw_get_element_by_id(String(id)); return handle < 0 ? null : __rw_node(handle); },
    createElement(tag) { return __rw_node(__rw_create_element(String(tag))); },
    createElementNS(namespace, tag) { return __rw_node(__rw_create_element_ns(String(namespace), String(tag))); },
    createTextNode(value) { return __rw_node(__rw_create_text_node(String(value))); },
    addEventListener() {}, removeEventListener() {},
};

const __rw_html_handle = __rw_query_selector('html');
document.documentElement = __rw_html_handle < 0 ? null : __rw_node(__rw_html_handle);
document.__handle = __rw_html_handle < 0 ? -1 : __rw_parent(__rw_html_handle);
document.head = document.querySelector('head');
document.body = document.querySelector('body');
document.scripts = document.querySelectorAll('script');
document.images = document.querySelectorAll('img');

