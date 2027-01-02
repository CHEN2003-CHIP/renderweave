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

const __rw_non_style_properties = ['innerHTML', 'outerHTML', 'innerText', 'textContent'];
const __rw_is_non_style_property = property => {
    if (typeof property !== 'string') return false;
    const lower = property.toLowerCase();
    return __rw_non_style_properties.some(name => lower.endsWith(name.toLowerCase()));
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
            if (__rw_is_non_style_property(property)) return undefined;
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
        has(target, property) {
            if (typeof property === 'symbol' || property in target) return true;
            // A real CSSStyleDeclaration does not contain DOM node content properties.
            // GSAP uses `property in target.style` to distinguish inline CSS values from
            // direct element properties; reporting these as style keys misroutes setters
            // such as `innerText` into ignored CSS declarations.
            return !__rw_is_non_style_property(property);
        },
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
const __rw_document_listeners = new Map();
const __rw_window_listeners = new Map();
const __rw_listener_key = (handle, event) => `${handle}:${event}`;

class __RWEvent {
    constructor(type, init = {}) {
        this.type = String(type);
        this.bubbles = !!init.bubbles;
        this.cancelable = !!init.cancelable;
        this.composed = !!init.composed;
        this.defaultPrevented = false;
        this.target = null;
        this.currentTarget = null;
        this.eventPhase = 0;
        this.isTrusted = false;
        this.timeStamp = typeof performance !== 'undefined' ? performance.now() : 0;
        this.__stopped = false;
        this.__immediateStopped = false;
        this.__dispatching = false;
        this.__path = [];
    }
    preventDefault() { if (this.cancelable) this.defaultPrevented = true; }
    stopPropagation() { this.__stopped = true; }
    stopImmediatePropagation() { this.__stopped = true; this.__immediateStopped = true; }
    composedPath() { return this.__path.slice(); }
}

class __RWCustomEvent extends __RWEvent {
    constructor(type, init = {}) { super(type, init); this.detail = init.detail === undefined ? null : init.detail; }
}

class __RWAbortSignal {
    constructor() {
        this.aborted = false;
        this.reason = undefined;
        this.onabort = null;
        this.__listeners = new Map();
    }
    addEventListener(type, listener, options) { __rw_add_listener(this.__listeners, String(type), listener, options); }
    removeEventListener(type, listener, options) { __rw_remove_listener(this.__listeners, String(type), listener, options); }
    dispatchEvent(event) { return __rw_dispatch_local_target(this, this.__listeners, event); }
    throwIfAborted() { if (this.aborted) throw this.reason; }
    static abort(reason) {
        const controller = new __RWAbortController();
        controller.abort(reason);
        return controller.signal;
    }
}

class __RWAbortController {
    constructor() { this.signal = new __RWAbortSignal(); }
    abort(reason) {
        if (this.signal.aborted) return;
        if (reason === undefined) {
            reason = new Error('The operation was aborted');
            reason.name = 'AbortError';
        }
        this.signal.aborted = true;
        this.signal.reason = reason;
        this.signal.dispatchEvent(new __RWEvent('abort'));
    }
}

function __rw_add_listener(map, type, listener, options) {
    if (listener == null) return;
    type = String(type);
    const once = typeof options === 'object' && options !== null ? !!options.once : false;
    const capture = typeof options === 'object' && options !== null ? !!options.capture : !!options;
    const records = map.get(type) || [];
    if (!records.some(record => record.listener === listener && record.capture === capture)) {
        records.push({ listener, once, capture });
        map.set(type, records);
    }
}

function __rw_remove_listener(map, type, listener, options) {
    type = String(type);
    const capture = typeof options === 'object' && options !== null ? !!options.capture : !!options;
    const records = map.get(type);
    if (!records) return;
    const remaining = records.filter(record => record.listener !== listener || record.capture !== capture);
    if (remaining.length) map.set(type, remaining); else map.delete(type);
}

function __rw_invoke_listeners(target, map, key, event) {
    const records = (map.get(key) || []).slice();
    for (const record of records) {
        const current = map.get(key) || [];
        if (!current.includes(record)) continue;
        if (record.once) __rw_remove_listener(map, key, record.listener, record.capture);
        try {
            if (typeof record.listener === 'function') record.listener.call(target, event);
            else if (typeof record.listener.handleEvent === 'function') record.listener.handleEvent(event);
        } catch (error) {
            __rw_console_messages.push('Uncaught event listener: ' + String(error));
        }
        if (event.__immediateStopped) break;
    }
}

function __rw_parent_event_target(target) {
    if (target === globalThis) return null;
    if (target === globalThis.document) return globalThis;
    return target.parentNode;
}

function __rw_dispatch_event(target, map, event) {
    if (!(event instanceof __RWEvent)) throw new TypeError('dispatchEvent expects an Event');
    if (event.__dispatching) throw new Error('InvalidStateError: event is already being dispatched');
    event.__dispatching = true;
    event.target = target;
    event.__path = [];
    let current = target;
    let first = true;
    while (current && (first || event.bubbles)) {
        first = false;
        if (event.__stopped) break;
        event.currentTarget = current;
        event.eventPhase = current === target ? 2 : 3;
        event.__path.push(current);
        const currentMap = current === globalThis ? __rw_window_listeners :
            current === globalThis.document ? __rw_document_listeners : __rw_listeners;
        const key = current === globalThis || current === globalThis.document ? event.type : __rw_listener_key(current.__handle, event.type);
        __rw_invoke_listeners(current, currentMap, key, event);
        if (!event.__immediateStopped) {
            const handler = current['on' + event.type];
            if (typeof handler === 'function') {
                try { if (handler.call(current, event) === false && event.cancelable) event.preventDefault(); }
                catch (error) { __rw_console_messages.push('Uncaught event listener: ' + String(error)); }
            }
        }
        if (event.__stopped || !event.bubbles) break;
        current = __rw_parent_event_target(current);
    }
    event.currentTarget = null;
    event.eventPhase = 0;
    event.__dispatching = false;
    return !event.defaultPrevented;
}

function __rw_dispatch_local_target(target, map, event) {
    if (!(event instanceof __RWEvent)) throw new TypeError('dispatchEvent expects an Event');
    if (event.__dispatching) throw new Error('InvalidStateError: event is already being dispatched');
    event.__dispatching = true;
    event.target = target;
    event.currentTarget = target;
    event.eventPhase = 2;
    event.__path = [target];
    __rw_invoke_listeners(target, map, event.type, event);
    if (!event.__immediateStopped) {
        const handler = target['on' + event.type];
        if (typeof handler === 'function') {
            try { if (handler.call(target, event) === false && event.cancelable) event.preventDefault(); }
            catch (error) { __rw_console_messages.push('Uncaught event listener: ' + String(error)); }
        }
    }
    event.currentTarget = null;
    event.eventPhase = 0;
    event.__dispatching = false;
    return !event.defaultPrevented;
}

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
    __rwSibling(offset, elementOnly) {
        const parent = __rw_parent(this.__handle);
        if (parent < 0) return null;
        const siblings = __rw_child_handles(parent).map(__rw_node);
        const index = siblings.findIndex(node => node && node.__handle === this.__handle);
        for (let cursor = index + offset; cursor >= 0 && cursor < siblings.length; cursor += offset) {
            if (!elementOnly || (siblings[cursor] && siblings[cursor].nodeType === 1)) return siblings[cursor] || null;
        }
        return null;
    }
    get previousSibling() { return this.__rwSibling(-1, false); }
    get nextSibling() { return this.__rwSibling(1, false); }
    get previousElementSibling() { return this.__rwSibling(-1, true); }
    get nextElementSibling() { return this.__rwSibling(1, true); }
    get isConnected() { let node = this; while (node && node.nodeType !== 9) node = node.parentNode; return !!node; }
    get textContent() { return __rw_text_content(this.__handle) || ''; }
    set textContent(value) { __rw_set_text_content(this.__handle, value == null ? '' : String(value)); }
    get nodeValue() { return this.nodeType === 3 ? this.textContent : null; }
    set nodeValue(value) { if (this.nodeType === 3) this.textContent = value; }
    appendChild(child) {
        if (!child || typeof child.__handle !== 'number') throw new TypeError('appendChild expects a Node');
        __rw_append_child(this.__handle, child.__handle);
        if (child.nodeType === 1 && child.localName === 'script') {
            __rw_queue_dynamic_script(child.__handle);
        }
        return child;
    }
    insertBefore(newNode, referenceNode) {
        if (!newNode || typeof newNode.__handle !== 'number') throw new TypeError('insertBefore expects a Node');
        if (!referenceNode) {
            __rw_append_child(this.__handle, newNode.__handle);
            if (newNode.nodeType === 1 && newNode.localName === 'script') __rw_queue_dynamic_script(newNode.__handle);
            return newNode;
        }
        __rw_insert_before(referenceNode.__handle, newNode.__handle);
        if (newNode.nodeType === 1 && newNode.localName === 'script') {
            __rw_queue_dynamic_script(newNode.__handle);
        }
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
        __rw_add_listener(__rw_listeners, __rw_listener_key(this.__handle, String(type)), listener, arguments[2]);
    }
    removeEventListener(type, listener) {
        __rw_remove_listener(__rw_listeners, __rw_listener_key(this.__handle, String(type)), listener, arguments[2]);
    }
    dispatchEvent(event) {
        return __rw_dispatch_event(this, __rw_listeners, event);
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
        let dataset;
        Object.defineProperty(this, 'dataset', {
            enumerable: true,
            get() {
                if (!dataset) {
                    const owner = this;
                    const attributeName = property => 'data-' + String(property)
                        .replace(/[A-Z]/g, letter => '-' + letter.toLowerCase());
                    dataset = new Proxy({}, {
                        get(_target, property) {
                            if (typeof property === 'symbol') return undefined;
                            const value = owner.getAttribute(attributeName(property));
                            return value === null ? undefined : value;
                        },
                        set(_target, property, value) {
                            if (typeof property === 'symbol') return false;
                            owner.setAttribute(attributeName(property), String(value));
                            return true;
                        },
                        deleteProperty(_target, property) {
                            if (typeof property === 'symbol') return false;
                            owner.removeAttribute(attributeName(property));
                            return true;
                        },
                    });
                }
                return dataset;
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
    get src() { return this.getAttribute('src') || ''; }
    set src(value) { this.setAttribute('src', value); }
    get type() { return this.getAttribute('type') || ''; }
    set type(value) { this.setAttribute('type', value); }
    get href() { return this.getAttribute('href') || ''; }
    set href(value) { this.setAttribute('href', value); }
    get rel() { return this.getAttribute('rel') || ''; }
    set rel(value) { this.setAttribute('rel', value); }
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
    set innerHTML(value) {
        const source = value == null ? '' : String(value);
        __rw_set_inner_html(this.__handle, source);
        if (/<script(?:\s|>)/i.test(source)) {
            __rw_report_diagnostic('scripts inserted through innerHTML are not executed yet');
        }
    }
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
    click() { this.dispatchEvent(new __RWEvent('click', { bubbles: true, cancelable: true })); }
}

class __RWSVGGeometryElement extends __RWElement {
    getTotalLength() {
        const values = __rw_svg_total_length(this.__handle) || [];
        if (values.length !== 1) throw new Error('getTotalLength is unavailable for this SVG element');
        return values[0];
    }
}

class __RWImageData {
    constructor(dataOrWidth, widthOrHeight, height) {
        if (typeof dataOrWidth === 'number') {
            this.width = dataOrWidth >>> 0;
            this.height = widthOrHeight >>> 0;
            this.data = new Uint8ClampedArray(this.width * this.height * 4);
        } else {
            this.data = dataOrWidth instanceof Uint8ClampedArray ? dataOrWidth : new Uint8ClampedArray(dataOrWidth);
            this.width = widthOrHeight >>> 0;
            this.height = height >>> 0;
            if (this.data.length !== this.width * this.height * 4) throw new RangeError('ImageData buffer size does not match dimensions');
        }
    }
}

class __RWCanvasGradient {
    constructor(context, id) {
        Object.defineProperty(this, '__context', { value: context, enumerable: false });
        Object.defineProperty(this, '__id', { value: id, enumerable: false });
    }
    addColorStop(offset, color) {
        offset = Number(offset);
        const status = __rw_canvas_gradient_add_stop(this.__context.__handle, this.__id, offset, String(color));
        if (status === 0) return;
        const error = new Error(status === 1 ? 'gradient stop offset must be between 0 and 1' :
            status === 2 ? 'invalid gradient color' : 'gradient belongs to a closed canvas');
        error.name = status === 1 ? 'IndexSizeError' : status === 2 ? 'SyntaxError' : 'InvalidStateError';
        throw error;
    }
}

class __RWCanvasPattern {
    constructor(context, id) {
        Object.defineProperty(this, '__context', { value: context, enumerable: false });
        Object.defineProperty(this, '__id', { value: id, enumerable: false });
    }
    setTransform(transform) {
        if (transform === null || transform === undefined || typeof transform !== 'object') {
            throw new TypeError('CanvasPattern.setTransform expects a DOMMatrix2DInit');
        }
        const read = (name, fallback) => transform[name] === undefined ? fallback : Number(transform[name]);
        const values = [read('a', 1), read('b', 0), read('c', 0), read('d', 1), read('e', 0), read('f', 0)];
        if (values.some(value => !Number.isFinite(value))) {
            throw new TypeError('CanvasPattern transform entries must be finite');
        }
        if (!__rw_canvas_pattern_set_transform(this.__context.__handle, this.__id, values)) {
            const error = new Error('CanvasPattern belongs to a closed canvas');
            error.name = 'InvalidStateError'; throw error;
        }
    }
}

function __encodeUtf8(value) {
    const output = [];
    for (let index = 0; index < value.length; index++) {
        let point = value.codePointAt(index);
        if (point > 0xffff) index++;
        if (point >= 0xd800 && point <= 0xdfff) point = 0xfffd;
        if (point <= 0x7f) output.push(point);
        else if (point <= 0x7ff) output.push(0xc0 | point >> 6, 0x80 | point & 0x3f);
        else if (point <= 0xffff) output.push(0xe0 | point >> 12, 0x80 | point >> 6 & 0x3f, 0x80 | point & 0x3f);
        else output.push(0xf0 | point >> 18, 0x80 | point >> 12 & 0x3f, 0x80 | point >> 6 & 0x3f, 0x80 | point & 0x3f);
    }
    return new Uint8Array(output);
}

function __decodeUtf8(bytes) {
    let output = '';
    for (let index = 0; index < bytes.length;) {
        const first = bytes[index++];
        let point, needed;
        if (first <= 0x7f) { point = first; needed = 0; }
        else if (first >= 0xc2 && first <= 0xdf) { point = first & 0x1f; needed = 1; }
        else if (first >= 0xe0 && first <= 0xef) { point = first & 0x0f; needed = 2; }
        else if (first >= 0xf0 && first <= 0xf4) { point = first & 0x07; needed = 3; }
        else { output += '\ufffd'; continue; }
        if (index + needed > bytes.length) { output += '\ufffd'; break; }
        let valid = true;
        for (let offset = 0; offset < needed; offset++) { const continuation = bytes[index + offset]; if ((continuation & 0xc0) !== 0x80) { valid = false; break; } point = point << 6 | continuation & 0x3f; }
        if (!valid) { output += '\ufffd'; continue; }
        index += needed;
        const overlong = needed === 2 && point < 0x800 || needed === 3 && point < 0x10000;
        if (overlong || point > 0x10ffff || point >= 0xd800 && point <= 0xdfff) output += '\ufffd';
        else if (point <= 0xffff) output += String.fromCharCode(point);
        else { point -= 0x10000; output += String.fromCharCode(0xd800 | point >> 10, 0xdc00 | point & 0x3ff); }
    }
    return output;
}

class __RWBlob {
    constructor(parts = [], options = {}) {
        const arrays = [];
        let size = 0;
        for (const part of parts) {
            let bytes;
            if (part instanceof __RWBlob) {
                bytes = part.__bytes;
            } else if (typeof part === 'string') {
                bytes = __encodeUtf8(part);
            } else if (part instanceof ArrayBuffer) {
                bytes = new Uint8Array(part);
            } else if (ArrayBuffer.isView(part)) {
                bytes = new Uint8Array(part.buffer, part.byteOffset, part.byteLength);
            } else {
                bytes = Uint8Array.from(part, value => Number(value) & 0xff);
            }
            arrays.push(bytes);
            size += bytes.length;
        }
        this.__bytes = new Uint8Array(size);
        let offset = 0;
        for (const bytes of arrays) { this.__bytes.set(bytes, offset); offset += bytes.length; }
        this.size = size;
        this.type = options && options.type ? String(options.type).toLowerCase() : '';
    }
    arrayBuffer() { const copy = this.__bytes.slice(); return Promise.resolve(copy.buffer); }
    bytes() { return Promise.resolve(this.__bytes.slice()); }
    text() { return Promise.resolve(__decodeUtf8(this.__bytes)); }
    slice(start = 0, end = this.size, type = '') {
        const bytes = this.__bytes.slice(start, end);
        return new __RWBlob([bytes], { type });
    }
}

class __RWImage {
    constructor(width, height) {
        this.__listeners = new Map();
        this.__imageId = -1;
        this.__src = '';
        this.naturalWidth = 0;
        this.naturalHeight = 0;
        this.width = Number(width) || 0;
        this.height = Number(height) || 0;
        this.complete = false;
        this.onload = null;
        this.onerror = null;
        this.crossOrigin = null;
    }
    get src() { return this.__src; }
    set src(value) {
        this.__src = String(value);
        this.complete = false;
        const result = __rw_load_image(this.__src);
        if (result && result[0] === 0) {
            this.__imageId = result[1];
            this.naturalWidth = result[2];
            this.naturalHeight = result[3];
            if (!this.width) this.width = this.naturalWidth;
            if (!this.height) this.height = this.naturalHeight;
            this.complete = true;
            queueMicrotask(() => this.dispatchEvent(new __RWEvent('load')));
        } else {
            this.__imageId = -1;
            this.naturalWidth = 0; this.naturalHeight = 0;
            this.complete = true;
            queueMicrotask(() => this.dispatchEvent(new __RWEvent('error')));
        }
    }
    addEventListener(type, listener, options) { __rw_add_listener(this.__listeners, String(type), listener, options); }
    removeEventListener(type, listener, options) { __rw_remove_listener(this.__listeners, String(type), listener, options); }
    dispatchEvent(event) { return __rw_dispatch_local_target(this, this.__listeners, event); }
}

class __RWDOMPointReadOnly {
    constructor(x = 0, y = 0, z = 0, w = 1) { this.x = Number(x); this.y = Number(y); this.z = Number(z); this.w = Number(w); }
    static fromPoint(point) { return new this(Number(point.x ?? 0), Number(point.y ?? 0), Number(point.z ?? 0), Number(point.w ?? 1)); }
    matrixTransform(matrix) {
        const [a, b, c, d, e, f] = __readMatrix2D(matrix);
        if (this.z !== 0 || this.w !== 1) { const error = new Error('3D DOMPoint matrixTransform is not supported'); error.name = 'NotSupportedError'; throw error; }
        return new __RWDOMPoint(a * this.x + c * this.y + e, b * this.x + d * this.y + f, 0, 1);
    }
    toJSON() { return { x: this.x, y: this.y, z: this.z, w: this.w }; }
}

class __RWDOMPoint extends __RWDOMPointReadOnly {}

class __RWDOMMatrixReadOnly {
    constructor(init = undefined) {
        let values = [1, 0, 0, 1, 0, 0];
        if (Array.isArray(init) || ArrayBuffer.isView(init)) {
            if (init.length !== 6 && init.length !== 16) throw new TypeError('DOMMatrix sequence must have 6 or 16 entries');
            values = init.length === 6 ? Array.from(init, Number) : [init[0], init[1], init[4], init[5], init[12], init[13]].map(Number);
        } else if (init && typeof init === 'object') {
            const read = (objectName, shortName) => init[objectName] !== undefined ? Number(init[objectName]) : init[shortName];
            values = [
                read('m11', 'a') ?? 1, read('m12', 'b') ?? 0, read('m21', 'c') ?? 0,
                read('m22', 'd') ?? 1, read('m41', 'e') ?? 0, read('m42', 'f') ?? 0,
            ].map(Number);
        } else if (init !== undefined) {
            throw new TypeError('unsupported DOMMatrix initializer');
        }
        this.__values = values;
        this.is2D = true;
    }
    __set(a, b, c, d, e, f) { this.__values = [a, b, c, d, e, f].map(Number); }
    get a() { return this.__values[0]; } set a(v) { this.__values[0] = Number(v); }
    get b() { return this.__values[1]; } set b(v) { this.__values[1] = Number(v); }
    get c() { return this.__values[2]; } set c(v) { this.__values[2] = Number(v); }
    get d() { return this.__values[3]; } set d(v) { this.__values[3] = Number(v); }
    get e() { return this.__values[4]; } set e(v) { this.__values[4] = Number(v); }
    get f() { return this.__values[5]; } set f(v) { this.__values[5] = Number(v); }
    get m11() { return this.a; } set m11(v) { this.a = v; }
    get m12() { return this.b; } set m12(v) { this.b = v; }
    get m21() { return this.c; } set m21(v) { this.c = v; }
    get m22() { return this.d; } set m22(v) { this.d = v; }
    get m41() { return this.e; } set m41(v) { this.e = v; }
    get m42() { return this.f; } set m42(v) { this.f = v; }
    get m13() { return 0; } get m14() { return 0; } get m23() { return 0; } get m24() { return 0; }
    get m31() { return 0; } get m32() { return 0; } get m33() { return 1; } get m34() { return 0; }
    get m43() { return 0; } get m44() { return 1; }
    get isIdentity() { const [a, b, c, d, e, f] = this.__values; return a === 1 && b === 0 && c === 0 && d === 1 && e === 0 && f === 0; }
    __multiply(other) {
        const [a1, b1, c1, d1, e1, f1] = this.__values;
        const [a2, b2, c2, d2, e2, f2] = other.__values;
        return [a1 * a2 + c1 * b2, b1 * a2 + d1 * b2, a1 * c2 + c1 * d2, b1 * c2 + d1 * d2, a1 * e2 + c1 * f2 + e1, b1 * e2 + d1 * f2 + f1];
    }
    translate(x, y, z = 0) { const result = new __RWDOMMatrix(this); result.translateSelf(x, y, z); return result; }
    scale(scaleX = 1, scaleY = scaleX, scaleZ = 1, originX = 0, originY = 0, originZ = 0) { const result = new __RWDOMMatrix(this); result.scaleSelf(scaleX, scaleY, scaleZ, originX, originY, originZ); return result; }
    rotate(rotX = 0, rotY = undefined, rotZ = undefined) { const result = new __RWDOMMatrix(this); result.rotateSelf(rotX, rotY, rotZ); return result; }
    multiply(other) { const result = new __RWDOMMatrix(this.__multiply(other)); return result; }
    inverse() { const result = new __RWDOMMatrix(this); result.invertSelf(); return result; }
    transformPoint(point) {
        const [a, b, c, d, e, f] = this.__values;
        const x = Number(point.x ?? 0), y = Number(point.y ?? 0);
        return new __RWDOMPoint(a * x + c * y + e, b * x + d * y + f, Number(point.z ?? 0), 1);
    }
    toFloat32Array() { return new Float32Array([this.a, this.b, 0, 0, this.c, this.d, 0, 0, 0, 0, 1, 0, this.e, this.f, 0, 1]); }
    toFloat64Array() { return new Float64Array([this.a, this.b, 0, 0, this.c, this.d, 0, 0, 0, 0, 1, 0, this.e, this.f, 0, 1]); }
    toJSON() { return { a: this.a, b: this.b, c: this.c, d: this.d, e: this.e, f: this.f, m11: this.m11, m12: this.m12, m21: this.m21, m22: this.m22, m41: this.m41, m42: this.m42, is2D: true, isIdentity: this.isIdentity }; }
    static fromMatrix(matrix = {}) { return new this(matrix); }
    static fromFloat32Array(array) { return new this(array); }
    static fromFloat64Array(array) { return new this(array); }
}

class __RWDOMMatrix extends __RWDOMMatrixReadOnly {
    __assign(values) { this.__values = values.map(Number); return this; }
    setMatrixValue(source) {
        const match = /^\s*(matrix|matrix3d)\((.*)\)\s*$/i.exec(String(source));
        if (!match) { const error = new Error('invalid DOMMatrix string'); error.name = 'SyntaxError'; throw error; }
        const body = match[2].trim(), entries = body === '' ? [] : body.split(/[\s,]+/);
        const count = match[1].toLowerCase() === 'matrix' ? 6 : 16;
        if (entries.length !== count || entries.some(entry => entry === '' || !Number.isFinite(Number(entry)))) { const error = new Error('invalid DOMMatrix values'); error.name = 'SyntaxError'; throw error; }
        const values = entries.map(Number);
        if (count === 6) return this.__assign(values);
        const affine = values[2] === 0 && values[3] === 0 && values[6] === 0 && values[7] === 0 && values[8] === 0 && values[9] === 0 && values[10] === 1 && values[11] === 0 && values[14] === 0 && values[15] === 1;
        if (!affine) { const error = new Error('3D or projective DOMMatrix values are not supported'); error.name = 'NotSupportedError'; throw error; }
        return this.__assign([values[0], values[1], values[4], values[5], values[12], values[13]]);
    }
    translateSelf(x, y, z = 0) { return this.__assign(this.__multiply({ __values: [1, 0, 0, 1, Number(x), Number(y)] })); }
    scaleSelf(scaleX = 1, scaleY = scaleX, scaleZ = 1, originX = 0, originY = 0, originZ = 0) {
        if (originX || originY) this.translateSelf(originX, originY, originZ);
        this.__assign(this.__multiply({ __values: [Number(scaleX), 0, 0, Number(scaleY), 0, 0] }));
        if (originX || originY) this.translateSelf(-originX, -originY, -originZ);
        return this;
    }
    rotateSelf(rotX = 0, rotY = undefined, rotZ = undefined) {
        if (rotY !== undefined || rotZ !== undefined) { if (Number(rotX) !== 0 || Number(rotY) !== 0) { const error = new Error('3D DOMMatrix rotation is not supported'); error.name = 'NotSupportedError'; throw error; } rotZ = Number(rotZ ?? 0); }
        else rotZ = Number(rotX);
        const radians = rotZ * Math.PI / 180, cosine = Math.cos(radians), sine = Math.sin(radians);
        return this.__assign(this.__multiply({ __values: [cosine, sine, -sine, cosine, 0, 0] }));
    }
    multiplySelf(other) { return this.__assign(this.__multiply(other)); }
    invertSelf() {
        const [a, b, c, d, e, f] = this.__values, determinant = a * d - b * c;
        if (!Number.isFinite(determinant) || Math.abs(determinant) < 1e-12) return this.__assign([NaN, NaN, NaN, NaN, NaN, NaN]);
        return this.__assign([d / determinant, -b / determinant, -c / determinant, a / determinant, (c * f - d * e) / determinant, (b * e - a * f) / determinant]);
    }
}

function __readMatrix2D(value) {
    if (!value || typeof value !== 'object') throw new TypeError('expected a matrix or matrix dictionary');
    const read = (longName, shortName, fallback) => value[longName] !== undefined ? Number(value[longName]) : value[shortName] !== undefined ? Number(value[shortName]) : fallback;
    const values = [read('a', 'm11', 1), read('b', 'm12', 0), read('c', 'm21', 0), read('d', 'm22', 1), read('e', 'm41', 0), read('f', 'm42', 0)];
    if (values.some(entry => !Number.isFinite(entry))) throw new TypeError('matrix entries must be finite');
    return values;
}

function __parseCanvasSpacing(value, fontSize) {
    const source = String(value).trim();
    if (source === '' || source.toLowerCase() === 'normal') return 0;
    const match = /^(-?(?:\d+(?:\.\d*)?|\.\d+))(px|em|rem|%)?$/i.exec(source);
    if (!match) return null;
    const amount = Number(match[1]), unit = (match[2] || 'px').toLowerCase();
    if (unit === 'px') return amount;
    if (unit === 'em') return amount * fontSize;
    if (unit === 'rem') return amount * 16;
    return amount * fontSize / 100;
}

class __RWPath2D {
    constructor(initializer = undefined) {
        this.__commands = [];
        if (initializer instanceof __RWPath2D) this.__commands = initializer.__commands.map(command => command.slice());
        else if (typeof initializer === 'string') __appendSvgPath(this, initializer);
        else if (initializer !== undefined) throw new TypeError('unsupported Path2D initializer');
    }
    __add(tag, ...values) { this.__commands.push([tag, ...values.map(Number)]); }
    __encode() { return this.__commands.flat(); }
    moveTo(x, y) { this.__add(0, x, y); }
    lineTo(x, y) { this.__add(1, x, y); }
    quadraticCurveTo(cx, cy, x, y) { this.__add(2, cx, cy, x, y); }
    bezierCurveTo(c1x, c1y, c2x, c2y, x, y) { this.__add(3, c1x, c1y, c2x, c2y, x, y); }
    closePath() { this.__add(4); }
    rect(x, y, width, height) { this.__add(5, x, y, width, height); }
    ellipse(x, y, radiusX, radiusY, rotation, startAngle, endAngle, anticlockwise = false) { this.__add(6, x, y, radiusX, radiusY, rotation, startAngle, endAngle, anticlockwise ? 1 : 0); }
    arc(x, y, radius, startAngle, endAngle, anticlockwise = false) { this.ellipse(x, y, radius, radius, 0, startAngle, endAngle, anticlockwise); }
    roundRect(x, y, width, height, radii = 0) {
        let entries = typeof radii === 'number' ? [radii] : Array.from(radii, Number);
        if (!entries.length) throw new RangeError('roundRect radii must not be empty');
        entries = entries.slice(0, 4).map(Number);
        if (entries.some(value => !Number.isFinite(value) || value < 0)) throw new RangeError('roundRect radii must be finite and non-negative');
        const corners = entries.length === 1 ? Array(4).fill(entries[0]) : entries.length === 2 ? [entries[0], entries[1], entries[0], entries[1]] : entries.length === 3 ? [entries[0], entries[1], entries[2], entries[1]] : entries;
        this.__add(7, x, y, width, height, ...corners);
    }
    arcTo(x1, y1, x2, y2, radius) {
        const values = [x1, y1, x2, y2, radius].map(Number);
        if (values.some(value => !Number.isFinite(value))) throw new TypeError('arcTo coordinates must be finite');
        if (values[4] < 0) throw new RangeError('arcTo radius must be non-negative');
        this.__add(9, ...values);
    }
    addPath(path, transform = undefined) {
        if (!(path instanceof __RWPath2D)) throw new TypeError('addPath expects Path2D');
        if (transform !== undefined) {
            const matrix = __readMatrix2D(transform);
            const encoded = path.__encode();
            this.__add(8, ...matrix, encoded.length, ...encoded);
            return;
        }
        for (const command of path.__commands) this.__commands.push(command.slice());
    }
}

function __appendSvgPath(path, source) {
    const pattern = /[a-zA-Z]|[-+]?(?:\d*\.\d+|\d+\.?)(?:[eE][-+]?\d+)?/g;
    const tokens = source.match(pattern) || [];
    if (source.replace(pattern, '').replace(/[\s,]/g, '') !== '') { const error = new Error('invalid SVG path data'); error.name = 'SyntaxError'; throw error; }
    let index = 0, command = '', x = 0, y = 0, startX = 0, startY = 0, cubicX = 0, cubicY = 0, quadX = 0, quadY = 0, previous = '';
    const next = () => {
        if (index >= tokens.length) { const error = new Error('truncated SVG path'); error.name = 'SyntaxError'; throw error; }
        const value = tokens[index++];
        if (/^[a-zA-Z]$/.test(value)) { const error = new Error('missing SVG path number'); error.name = 'SyntaxError'; throw error; }
        const number = Number(value);
        if (!Number.isFinite(number)) { const error = new Error('non-finite SVG path number'); error.name = 'SyntaxError'; throw error; }
        return number;
    };
    const more = () => index < tokens.length && !/^[a-zA-Z]$/.test(tokens[index]);
    const angle = (ux, uy, vx, vy) => Math.atan2(ux * vy - uy * vx, ux * vx + uy * vy);
    while (index < tokens.length) {
        if (/^[a-zA-Z]$/.test(tokens[index])) command = tokens[index++];
        else if (!command) { const error = new Error('SVG path must start with a command'); error.name = 'SyntaxError'; throw error; }
        const relative = command === command.toLowerCase(), code = command.toUpperCase();
        if (!'MLHVCSQTAZ'.includes(code)) { const error = new Error('unsupported SVG path command ' + command); error.name = 'SyntaxError'; throw error; }
        let first = true;
        do {
            if (code === 'Z') { path.closePath(); x = startX; y = startY; previous = code; break; }
            if (code === 'M' && first) {
                const nx = next() + (relative ? x : 0), ny = next() + (relative ? y : 0);
                path.moveTo(nx, ny); x = startX = nx; y = startY = ny; previous = 'M'; command = relative ? 'l' : 'L';
            } else if (code === 'M' || code === 'L') {
                const nx = next() + (relative ? x : 0), ny = next() + (relative ? y : 0);
                path.lineTo(nx, ny); x = nx; y = ny; previous = 'L';
            } else if (code === 'H') { const nx = next() + (relative ? x : 0); path.lineTo(nx, y); x = nx; previous = 'H';
            } else if (code === 'V') { const ny = next() + (relative ? y : 0); path.lineTo(x, ny); y = ny; previous = 'V';
            } else if (code === 'C') {
                const ox = relative ? x : 0, oy = relative ? y : 0;
                const x1 = next() + ox, y1 = next() + oy, x2 = next() + ox, y2 = next() + oy, nx = next() + ox, ny = next() + oy;
                path.bezierCurveTo(x1, y1, x2, y2, nx, ny); cubicX = x2; cubicY = y2; x = nx; y = ny; previous = 'C';
            } else if (code === 'S') {
                const ox = relative ? x : 0, oy = relative ? y : 0, reflect = previous === 'C' || previous === 'S';
                const x1 = reflect ? 2 * x - cubicX : x, y1 = reflect ? 2 * y - cubicY : y;
                const x2 = next() + ox, y2 = next() + oy, nx = next() + ox, ny = next() + oy;
                path.bezierCurveTo(x1, y1, x2, y2, nx, ny); cubicX = x2; cubicY = y2; x = nx; y = ny; previous = 'S';
            } else if (code === 'Q') {
                const ox = relative ? x : 0, oy = relative ? y : 0;
                const cx = next() + ox, cy = next() + oy, nx = next() + ox, ny = next() + oy;
                path.quadraticCurveTo(cx, cy, nx, ny); quadX = cx; quadY = cy; x = nx; y = ny; previous = 'Q';
            } else if (code === 'T') {
                const ox = relative ? x : 0, oy = relative ? y : 0, reflect = previous === 'Q' || previous === 'T';
                const cx = reflect ? 2 * x - quadX : x, cy = reflect ? 2 * y - quadY : y, nx = next() + ox, ny = next() + oy;
                path.quadraticCurveTo(cx, cy, nx, ny); quadX = cx; quadY = cy; x = nx; y = ny; previous = 'T';
            } else if (code === 'A') {
                let rx = Math.abs(next()), ry = Math.abs(next()), rotation = next() * Math.PI / 180;
                const large = next() !== 0, sweep = next() !== 0, ox = relative ? x : 0, oy = relative ? y : 0, ex = next() + ox, ey = next() + oy;
                if (rx === 0 || ry === 0 || (x === ex && y === ey)) { path.lineTo(ex, ey); x = ex; y = ey; previous = 'A'; continue; }
                const cosine = Math.cos(rotation), sine = Math.sin(rotation), dx = (x - ex) / 2, dy = (y - ey) / 2;
                const px = cosine * dx + sine * dy, py = -sine * dx + cosine * dy;
                const lambda = px * px / (rx * rx) + py * py / (ry * ry);
                if (lambda > 1) { const scale = Math.sqrt(lambda); rx *= scale; ry *= scale; }
                const numerator = Math.max(0, rx * rx * ry * ry - rx * rx * py * py - ry * ry * px * px), denominator = rx * rx * py * py + ry * ry * px * px;
                const factor = (large === sweep ? -1 : 1) * Math.sqrt(numerator / denominator), cpx = factor * rx * py / ry, cpy = factor * -ry * px / rx;
                const cx = cosine * cpx - sine * cpy + (x + ex) / 2, cy = sine * cpx + cosine * cpy + (y + ey) / 2;
                const ux = (px - cpx) / rx, uy = (py - cpy) / ry, vx = (-px - cpx) / rx, vy = (-py - cpy) / ry;
                let theta = angle(1, 0, ux, uy), delta = angle(ux, uy, vx, vy);
                if (!sweep && delta > 0) delta -= Math.PI * 2; else if (sweep && delta < 0) delta += Math.PI * 2;
                const segments = Math.max(1, Math.ceil(Math.abs(delta) / (Math.PI / 2)));
                for (let segment = 0; segment < segments; segment++) {
                    const a0 = theta + delta * segment / segments, a1 = theta + delta * (segment + 1) / segments, alpha = 4 / 3 * Math.tan((a1 - a0) / 4);
                    const point = a => { const ex0 = rx * Math.cos(a), ey0 = ry * Math.sin(a); return [cx + cosine * ex0 - sine * ey0, cy + sine * ex0 + cosine * ey0]; };
                    const tangent = a => { const tx = -rx * Math.sin(a), ty = ry * Math.cos(a); return [cosine * tx - sine * ty, sine * tx + cosine * ty]; };
                    const [p0x, p0y] = point(a0), [p1x, p1y] = point(a1), [t0x, t0y] = tangent(a0), [t1x, t1y] = tangent(a1);
                    path.bezierCurveTo(p0x + alpha * t0x, p0y + alpha * t0y, p1x - alpha * t1x, p1y - alpha * t1y, p1x, p1y);
                }
                x = ex; y = ey; previous = 'A';
            }
            first = false;
        } while (more() && code !== 'Z');
    }
}

class __RWCanvasRenderingContext2D {
    constructor(canvas, handle) {
        Object.defineProperty(this, '__handle', { value: handle, enumerable: false });
        this.canvas = canvas;
        this.__lineCap = 'butt';
        this.__lineJoin = 'miter';
        this.__miterLimit = 10;
        this.__direction = 'ltr';
        this.__shadowColor = 'rgba(0, 0, 0, 0)';
        this.__shadowBlur = 0;
        this.__shadowOffsetX = 0;
        this.__shadowOffsetY = 0;
        this.__gradients = new Map();
        this.__patterns = new Map();
    }
    get fillStyle() {
        const gradient = __rw_canvas_fill_gradient_id(this.__handle);
        if (gradient >= 0) return this.__gradients.get(gradient);
        const pattern = __rw_canvas_fill_pattern_id(this.__handle);
        return pattern >= 0 ? this.__patterns.get(pattern) : __rw_canvas_fill_style(this.__handle);
    }
    set fillStyle(value) {
        if (value instanceof __RWCanvasGradient) {
            if (value.__context !== this) throw new TypeError('CanvasGradient belongs to another context');
            __rw_canvas_set_fill_gradient(this.__handle, value.__id);
        } else if (value instanceof __RWCanvasPattern) {
            if (value.__context !== this) throw new TypeError('CanvasPattern belongs to another context');
            __rw_canvas_set_fill_pattern(this.__handle, value.__id);
        } else {
            __rw_canvas_set_fill_style(this.__handle, String(value));
        }
    }
    get strokeStyle() {
        const gradient = __rw_canvas_stroke_gradient_id(this.__handle);
        if (gradient >= 0) return this.__gradients.get(gradient);
        const pattern = __rw_canvas_stroke_pattern_id(this.__handle);
        return pattern >= 0 ? this.__patterns.get(pattern) : __rw_canvas_stroke_style(this.__handle);
    }
    set strokeStyle(value) {
        if (value instanceof __RWCanvasGradient) {
            if (value.__context !== this) throw new TypeError('CanvasGradient belongs to another context');
            __rw_canvas_set_stroke_gradient(this.__handle, value.__id);
        } else if (value instanceof __RWCanvasPattern) {
            if (value.__context !== this) throw new TypeError('CanvasPattern belongs to another context');
            __rw_canvas_set_stroke_pattern(this.__handle, value.__id);
        } else {
            __rw_canvas_set_stroke_style(this.__handle, String(value));
        }
    }
    get lineWidth() { return __rw_canvas_line_width(this.__handle); }
    set lineWidth(value) { __rw_canvas_set_line_width(this.__handle, Number(value)); }
    get globalAlpha() { return __rw_canvas_global_alpha(this.__handle); }
    set globalAlpha(value) { __rw_canvas_set_global_alpha(this.__handle, Number(value)); }
    get globalCompositeOperation() { return __rw_canvas_composite(this.__handle); }
    set globalCompositeOperation(value) { __rw_canvas_set_composite(this.__handle, String(value)); }
    get lineCap() { return this.__lineCap; }
    set lineCap(value) { value = String(value); if (__rw_canvas_set_line_cap(this.__handle, value)) this.__lineCap = value; }
    get lineJoin() { return this.__lineJoin; }
    set lineJoin(value) { value = String(value); if (__rw_canvas_set_line_join(this.__handle, value)) this.__lineJoin = value; }
    get miterLimit() { return this.__miterLimit; }
    set miterLimit(value) { value = Number(value); if (__rw_canvas_set_miter_limit(this.__handle, value)) this.__miterLimit = value; }
    get lineDashOffset() { return __rw_canvas_line_dash_offset(this.__handle); }
    set lineDashOffset(value) { __rw_canvas_set_line_dash_offset(this.__handle, Number(value)); }
    get font() { return __rw_canvas_font(this.__handle); }
    set font(value) { __rw_canvas_set_font(this.__handle, String(value)); }
    get textAlign() { return __rw_canvas_text_align(this.__handle); }
    set textAlign(value) { __rw_canvas_set_text_align(this.__handle, String(value)); }
    get textBaseline() { return __rw_canvas_text_baseline(this.__handle); }
    set textBaseline(value) { __rw_canvas_set_text_baseline(this.__handle, String(value)); }
    get imageSmoothingEnabled() { return __rw_canvas_image_smoothing(this.__handle); }
    set imageSmoothingEnabled(value) { __rw_canvas_set_image_smoothing(this.__handle, !!value); }
    get letterSpacing() { return __rw_canvas_letter_spacing(this.__handle) + 'px'; }
    set letterSpacing(value) { const size = Number((/(\d+(?:\.\d+)?)px/i.exec(this.font) || [0, 10])[1]); const parsed = __parseCanvasSpacing(value, size); if (parsed !== null) __rw_canvas_set_letter_spacing(this.__handle, parsed); }
    get wordSpacing() { return __rw_canvas_word_spacing(this.__handle) + 'px'; }
    set wordSpacing(value) { const size = Number((/(\d+(?:\.\d+)?)px/i.exec(this.font) || [0, 10])[1]); const parsed = __parseCanvasSpacing(value, size); if (parsed !== null) __rw_canvas_set_word_spacing(this.__handle, parsed); }
    get direction() { return this.__direction; }
    set direction(value) { this.__direction = String(value); }
    get filter() { return __rw_canvas_filter(this.__handle); }
    set filter(value) { __rw_canvas_set_filter(this.__handle, String(value)); }
    get shadowColor() { return __rw_canvas_shadow_color(this.__handle); }
    set shadowColor(value) { __rw_canvas_set_shadow_color(this.__handle, String(value)); }
    get shadowBlur() { return __rw_canvas_shadow_blur(this.__handle); }
    set shadowBlur(value) { __rw_canvas_set_shadow_blur(this.__handle, Number(value)); }
    get shadowOffsetX() { return __rw_canvas_shadow_offset_x(this.__handle); }
    set shadowOffsetX(value) { __rw_canvas_set_shadow_offset_x(this.__handle, Number(value)); }
    get shadowOffsetY() { return __rw_canvas_shadow_offset_y(this.__handle); }
    set shadowOffsetY(value) { __rw_canvas_set_shadow_offset_y(this.__handle, Number(value)); }

    save() { __rw_canvas_save(this.__handle); }
    restore() { __rw_canvas_restore(this.__handle); }
    reset() { __rw_canvas_reset_context(this.__handle); }
    isContextLost() { return false; }
    resetTransform() { __rw_canvas_reset_transform(this.__handle); }
    isPointInPath(x, y, fillRule = 'nonzero') {
        if (x instanceof __RWPath2D) { const rule = arguments.length >= 4 ? arguments[3] : fillRule; return __rw_canvas_point_in_path_data(this.__handle, x.__encode(), Number(y), Number(arguments[2]), String(rule) === 'evenodd'); }
        fillRule = String(fillRule);
        if (fillRule !== 'nonzero' && fillRule !== 'evenodd') throw new TypeError('unknown fill rule');
        return __rw_canvas_is_point_in_path(this.__handle, Number(x), Number(y), fillRule === 'evenodd');
    }
    isPointInStroke(x, y) {
        if (x instanceof __RWPath2D) return __rw_canvas_point_in_stroke_path_data(this.__handle, x.__encode(), Number(y), Number(arguments[2]));
        return __rw_canvas_is_point_in_stroke(this.__handle, Number(x), Number(y));
    }
    getTransform() { const values = __rw_canvas_transform_values(this.__handle); return values.length === 6 ? new __RWDOMMatrix(values) : new __RWDOMMatrix(); }
    get currentTransform() { return this.getTransform(); }
    set currentTransform(value) { const matrix = __readMatrix2D(value); __rw_canvas_set_transform(this.__handle, ...matrix); }
    setTransform(a, b, c, d, e, f) { const matrix = b === undefined && a && typeof a === 'object' ? __readMatrix2D(a) : __readMatrix2D({ a, b, c, d, e, f }); __rw_canvas_set_transform(this.__handle, ...matrix); }
    transform(a, b, c, d, e, f) { const matrix = b === undefined && a && typeof a === 'object' ? __readMatrix2D(a) : __readMatrix2D({ a, b, c, d, e, f }); __rw_canvas_transform(this.__handle, ...matrix); }
    translate(x, y) { __rw_canvas_translate(this.__handle, Number(x), Number(y)); }
    scale(x, y) { __rw_canvas_scale(this.__handle, Number(x), Number(y)); }
    rotate(angle) { __rw_canvas_rotate(this.__handle, Number(angle)); }
    fillRect(x, y, width, height) { __rw_canvas_fill_rect(this.__handle, Number(x), Number(y), Number(width), Number(height)); }
    clearRect(x, y, width, height) { __rw_canvas_clear_rect(this.__handle, Number(x), Number(y), Number(width), Number(height)); }
    strokeRect(x, y, width, height) { __rw_canvas_stroke_rect(this.__handle, Number(x), Number(y), Number(width), Number(height)); }
    beginPath() { __rw_canvas_begin_path(this.__handle); }
    closePath() { __rw_canvas_close_path(this.__handle); }
    moveTo(x, y) { __rw_canvas_move_to(this.__handle, Number(x), Number(y)); }
    lineTo(x, y) { __rw_canvas_line_to(this.__handle, Number(x), Number(y)); }
    quadraticCurveTo(cpx, cpy, x, y) { __rw_canvas_quad_to(this.__handle, Number(cpx), Number(cpy), Number(x), Number(y)); }
    bezierCurveTo(cp1x, cp1y, cp2x, cp2y, x, y) { __rw_canvas_bezier_curve_to(this.__handle, Number(cp1x), Number(cp1y), Number(cp2x), Number(cp2y), Number(x), Number(y)); }
    rect(x, y, width, height) { __rw_canvas_rect(this.__handle, Number(x), Number(y), Number(width), Number(height)); }
    roundRect(x, y, width, height, radii = 0) {
        let entries = typeof radii === 'number' ? [radii] : Array.from(radii, Number);
        if (entries.length === 0) throw new RangeError('roundRect radii must not be empty');
        entries = entries.slice(0, 4).map(Number);
        if (entries.some(value => !Number.isFinite(value) || value < 0)) throw new RangeError('roundRect radii must be finite and non-negative');
        const corners = entries.length === 1 ? [entries[0], entries[0], entries[0], entries[0]] :
            entries.length === 2 ? [entries[0], entries[1], entries[0], entries[1]] :
            entries.length === 3 ? [entries[0], entries[1], entries[2], entries[1]] : entries;
        __rw_canvas_round_rect(this.__handle, Number(x), Number(y), Number(width), Number(height), corners);
    }
    arc(x, y, radius, startAngle, endAngle, anticlockwise = false) { __rw_canvas_arc(this.__handle, Number(x), Number(y), Number(radius), Number(startAngle), Number(endAngle), anticlockwise ? 1 : 0); }
    ellipse(x, y, radiusX, radiusY, rotation, startAngle, endAngle, anticlockwise = false) { __rw_canvas_ellipse(this.__handle, [Number(x), Number(y), Number(radiusX), Number(radiusY), Number(rotation), Number(startAngle), Number(endAngle), anticlockwise ? 1 : 0]); }
    fill(fillRule = 'nonzero') {
        if (fillRule instanceof __RWPath2D) { const rule = arguments.length > 1 ? arguments[1] : 'nonzero'; __rw_canvas_fill_path_data(this.__handle, fillRule.__encode(), String(rule) === 'evenodd'); return; }
        if (String(fillRule) === 'evenodd') __rw_canvas_fill_evenodd(this.__handle); else __rw_canvas_fill_default(this.__handle);
    }
    stroke(path = undefined) { if (path instanceof __RWPath2D) __rw_canvas_stroke_path_data(this.__handle, path.__encode()); else __rw_canvas_stroke(this.__handle); }
    clip(fillRule = 'nonzero') {
        if (fillRule instanceof __RWPath2D) { const rule = arguments.length > 1 ? arguments[1] : 'nonzero'; __rw_canvas_clip_path_data(this.__handle, fillRule.__encode(), String(rule) === 'evenodd'); return; }
        if (String(fillRule) === 'evenodd') __rw_canvas_clip_evenodd(this.__handle); else __rw_canvas_clip_default(this.__handle);
    }
    fillText(text, x, y) {
        const status = __rw_canvas_fill_text(this.__handle, String(text), Number(x), Number(y));
        if (status === 0) return;
        const messages = [null, 'no matching local system font is available for this canvas font',
            'invalid Canvas text paint', 'invalid Canvas text coordinates'];
        const error = new Error(messages[status] || 'Canvas fillText failed');
        error.name = status === 3 ? 'IndexSizeError' : 'NotSupportedError';
        throw error;
    }
    strokeText(text, x, y) {
        const status = __rw_canvas_stroke_text(this.__handle, String(text), Number(x), Number(y));
        if (status === 0) return;
        const messages = [null, 'no matching local system font is available for this canvas font',
            null, 'invalid Canvas text coordinates'];
        const error = new Error(messages[status] || 'Canvas strokeText failed');
        error.name = status === 3 ? 'IndexSizeError' : 'NotSupportedError';
        throw error;
    }
    measureText(text) {
        const metrics = __rw_canvas_measure_text(this.__handle, String(text));
        if (!metrics || metrics.length < 3) {
            const error = new Error('no matching local system font is available for this canvas font'); error.name = 'NotSupportedError'; throw error;
        }
        return {
            width: metrics[0], actualBoundingBoxLeft: 0, actualBoundingBoxRight: metrics[0],
            actualBoundingBoxAscent: metrics[1], actualBoundingBoxDescent: metrics[2],
            fontBoundingBoxLeft: 0, fontBoundingBoxRight: metrics[0],
            fontBoundingBoxAscent: metrics[1], fontBoundingBoxDescent: metrics[2],
            emHeightAscent: metrics[1], emHeightDescent: metrics[2],
            alphabeticBaseline: 0, hangingBaseline: metrics[1], ideographicBaseline: -metrics[2],
        };
    }
    drawImage(source, ...position) {
        if (position.length !== 2 && position.length !== 4 && position.length !== 8) {
            const error = new Error('drawImage expects 3, 5 or 9 arguments');
            error.name = 'TypeError'; throw error;
        }
        const values = position.map(Number);
        if (values.some(value => !Number.isFinite(value))) throw new TypeError('drawImage coordinates must be finite');
        let status;
        if (source instanceof __RWCanvasElement || source instanceof __RWOffscreenCanvas || source instanceof __RWImageBitmap) {
            if (source instanceof __RWImageBitmap && source.closed) {
                const error = new Error('closed ImageBitmap cannot be drawn'); error.name = 'InvalidStateError'; throw error;
            }
            const surface = source.__canvas || source;
            if (!surface.__context) surface.getContext('2d');
            status = __rw_canvas_draw_canvas(this.__handle, surface.__handle, values);
        } else if (source instanceof __RWImage) {
            if (!source.complete || source.__imageId < 0) {
                const error = new Error('image has not loaded successfully');
                error.name = 'InvalidStateError'; throw error;
            }
            status = __rw_canvas_draw_decoded_image(this.__handle, source.__imageId, values);
        } else {
            const error = new Error('RenderWeave Canvas2D.drawImage supports canvas and decoded Image sources');
            error.name = 'NotSupportedError'; throw error;
        }
        if (status === 0) return;
        const error = new Error(status === 1 ? 'drawImage source surface is unavailable' : 'invalid drawImage geometry');
        error.name = status === 1 ? 'InvalidStateError' : 'IndexSizeError';
        throw error;
    }
    createLinearGradient(x0, y0, x1, y1) {
        const id = __rw_canvas_create_linear_gradient(this.__handle, Number(x0), Number(y0), Number(x1), Number(y1));
        if (id < 0) throw new Error('canvas is not initialized');
        const gradient = new __RWCanvasGradient(this, id);
        this.__gradients.set(id, gradient);
        return gradient;
    }
    createRadialGradient(x0, y0, r0, x1, y1, r1) {
        const values = [x0, y0, r0, x1, y1, r1].map(Number);
        if (values.some(value => !Number.isFinite(value))) throw new TypeError('radial gradient coordinates must be finite');
        if (values[2] < 0 || values[5] < 0) {
            const error = new Error('radial gradient radii must be non-negative'); error.name = 'IndexSizeError'; throw error;
        }
        const id = __rw_canvas_create_radial_gradient(this.__handle, ...values);
        if (id < 0) throw new Error('canvas is not initialized');
        const gradient = new __RWCanvasGradient(this, id);
        this.__gradients.set(id, gradient);
        return gradient;
    }
    createConicGradient(startAngle, x, y) {
        const values = [startAngle, x, y].map(Number);
        if (values.some(value => !Number.isFinite(value))) throw new TypeError('conic gradient coordinates must be finite');
        const id = __rw_canvas_create_conic_gradient(this.__handle, ...values);
        if (id < 0) throw new Error('canvas is not initialized');
        const gradient = new __RWCanvasGradient(this, id);
        this.__gradients.set(id, gradient);
        return gradient;
    }
    createPattern(source, repetition = 'repeat') {
        repetition = String(repetition).toLowerCase();
        if (!['repeat', 'repeat-x', 'repeat-y', 'no-repeat'].includes(repetition)) {
            const error = new Error('invalid CanvasPattern repetition');
            error.name = 'SyntaxError'; throw error;
        }
        let id;
        if (source instanceof __RWCanvasElement || source instanceof __RWOffscreenCanvas || source instanceof __RWImageBitmap) {
            if (source instanceof __RWImageBitmap && source.closed) {
                const error = new Error('closed ImageBitmap cannot create a pattern'); error.name = 'InvalidStateError'; throw error;
            }
            const surface = source.__canvas || source;
            if (!surface.__context) surface.getContext('2d');
            id = __rw_canvas_create_pattern_canvas(this.__handle, surface.__handle, repetition);
        } else if (source instanceof __RWImage) {
            if (!source.complete || source.__imageId < 0) {
                const error = new Error('image has not loaded successfully');
                error.name = 'InvalidStateError'; throw error;
            }
            id = __rw_canvas_create_pattern_image(this.__handle, source.__imageId, repetition);
        } else {
            const error = new Error('createPattern supports canvas and decoded Image sources');
            error.name = 'TypeError'; throw error;
        }
        if (id < 0) throw new Error('cannot create CanvasPattern from the source');
        const pattern = new __RWCanvasPattern(this, id);
        this.__patterns.set(id, pattern);
        return pattern;
    }
    createImageData(width, height) {
        width = Math.trunc(Number(width)); height = Math.trunc(Number(height));
        if (!(width > 0) || !(height > 0)) throw new RangeError('createImageData dimensions must be positive');
        return new __RWImageData(width, height);
    }
    getImageData(sx, sy, width, height) {
        sx = Math.trunc(Number(sx)); sy = Math.trunc(Number(sy));
        width = Math.trunc(Number(width)); height = Math.trunc(Number(height));
        if (!(width > 0) || !(height > 0)) throw new RangeError('getImageData dimensions must be positive');
        return new __RWImageData(new Uint8ClampedArray(__rw_canvas_get_image_data(this.__handle, sx, sy, width, height)), width, height);
    }
    putImageData(imageData, dx, dy, dirtyX = 0, dirtyY = 0, dirtyWidth = imageData.width, dirtyHeight = imageData.height) {
        if (!imageData || !(imageData.data instanceof Uint8ClampedArray)) throw new TypeError('putImageData expects ImageData');
        dx = Math.trunc(Number(dx)); dy = Math.trunc(Number(dy));
        dirtyX = Math.trunc(Number(dirtyX)); dirtyY = Math.trunc(Number(dirtyY));
        dirtyWidth = Math.trunc(Number(dirtyWidth)); dirtyHeight = Math.trunc(Number(dirtyHeight));
        const left = Math.max(0, dirtyX), top = Math.max(0, dirtyY);
        const right = Math.min(imageData.width, dirtyX + dirtyWidth), bottom = Math.min(imageData.height, dirtyY + dirtyHeight);
        const width = right - left, height = bottom - top;
        if (width <= 0 || height <= 0) return;
        const pixels = new Uint8ClampedArray(width * height * 4);
        for (let row = 0; row < height; row++) {
            const source = ((top + row) * imageData.width + left) * 4;
            pixels.set(imageData.data.subarray(source, source + width * 4), row * width * 4);
        }
        __rw_canvas_put_image_data(this.__handle, dx + left, dy + top, width, height, Array.from(pixels));
    }
    setLineDash(segments) {
        const values = Array.from(segments, Number);
        if (values.some(value => !Number.isFinite(value) || value < 0)) throw new TypeError('line dash values must be finite and non-negative');
        if (!__rw_canvas_set_line_dash(this.__handle, values)) throw new TypeError('invalid line dash');
    }
    getLineDash() { return __rw_canvas_line_dashes(this.__handle); }
    arcTo(x1, y1, x2, y2, radius) {
        const values = [x1, y1, x2, y2, radius].map(Number);
        if (values.some(value => !Number.isFinite(value))) throw new TypeError('arcTo coordinates must be finite');
        if (values[4] < 0) {
            const error = new Error('arcTo radius must be non-negative');
            error.name = 'IndexSizeError'; throw error;
        }
        __rw_canvas_arc_to(this.__handle, ...values);
    }
}

class __RWWebGLBuffer {
    constructor(id) { Object.defineProperty(this, '__id', { value: id, enumerable: false }); }
}

class __RWWebGLTexture {
    constructor(id) { Object.defineProperty(this, '__id', { value: id, enumerable: false }); }
}

class __RWWebGLFramebuffer {
    constructor(id) { Object.defineProperty(this, '__id', { value: id, enumerable: false }); }
}

class __RWWebGLRenderbuffer {
    constructor(id) { Object.defineProperty(this, '__id', { value: id, enumerable: false }); }
}

class __RWWebGLVertexArrayObject {}

class __RWWebGLShader {
    constructor(type) { this.__type = type; this.__source = ''; this.__compiled = false; this.__log = ''; this.__deleted = false; this.__nagaId = 0; }
}

class __RWWebGLProgram {
    constructor() { this.__vertex = null; this.__fragment = null; this.__linked = false; this.__log = ''; this.__attribute = null; this.__offset = null; this.__color = null; this.__bindings = new Map(); this.__deleted = false; this.__nagaId = 0; this.__reflection = null; }
}

function __rw_gl_type_enum(code) {
    return [0x1406, 0x8B50, 0x8B51, 0x8B52, 0x1404, 0x8B53, 0x8B54, 0x8B55,
        0x8B56, 0x8B57, 0x8B58, 0x8B59, 0x1405, 0x8DC6, 0x8DC7, 0x8DC8,
        0x8B5A, 0x8B5B, 0x8B5C, 0x8B5E][code] ?? 0;
}

function __rw_compile_simple_shader(shader) {
    const source = shader.__source.replace(/\/\*[\s\S]*?\*\//g, '').replace(/\/\/.*$/gm, '').replace(/\s+/g, ' ').trim();
    if (shader.__type === 0x8B31) { // VERTEX_SHADER
        const attribute = /attribute\s+vec2\s+(\w+)\s*;/.exec(source);
        const uniform = /uniform\s+vec2\s+(\w+)\s*;/.exec(source);
        const matrix = /uniform\s+mat4\s+(\w+)\s*;/.exec(source);
        if (!attribute || !/void\s+main\s*\(\s*\)/.test(source) || !source.includes('gl_Position')) return null;
        const offset = uniform && new RegExp(`vec4\\s*\\(\\s*${attribute[1]}\\s*\\+\\s*${uniform[1]}`).test(source) ? uniform[1] : null;
        if (uniform && !offset) return null;
        const usesMatrix = matrix && new RegExp(`${matrix[1]}\\s*\\*\\s*vec4\\s*\\(\\s*${attribute[1]}`).test(source) ? matrix[1] : null;
        if (matrix && !usesMatrix) return null;
        return { attribute: attribute[1], offset, matrix: usesMatrix };
    }
    if (shader.__type === 0x8B30) { // FRAGMENT_SHADER
        const color = /uniform\s+vec4\s+(\w+)\s*;/.exec(source);
        if (!/void\s+main\s*\(\s*\)/.test(source)) return null;
        if (color && new RegExp(`gl_FragColor\\s*=\\s*${color[1]}\\s*;`).test(source)) return { color: color[1], literal: null };
        const rgb = /uniform\s+vec3\s+(\w+)\s*;/.exec(source);
        if (rgb && new RegExp(`gl_FragColor\\s*=\\s*vec4\\s*\\(\\s*${rgb[1]}\\s*,\\s*1\\.0\\s*\\)`).test(source)) return { color: rgb[1], rgb: true, literal: null };
        const literal = /gl_FragColor\s*=\s*vec4\(\s*([-\d.]+)\s*,\s*([-\d.]+)\s*,\s*([-\d.]+)\s*,\s*([-\d.]+)\s*\)\s*;/.exec(source);
        if (literal) return { color: null, literal: literal.slice(1, 5).map(Number) };
        return null;
    }
    return null;
}

class __RWWebGLRenderingContext {
    constructor(canvas, handle) {
        Object.defineProperty(this, '__handle', { value: handle, enumerable: false });
        this.canvas = canvas;
        this.__enabled = new Set();
        this.__error = 0;
        this.__buffers = new Map();
        this.__textures = new Map();
        this.__framebuffers = new Map();
        this.__renderbuffers = new Map();
        this.__framebuffer = null;
        this.__renderbuffer = null;
        this.__arrayBuffer = null;
        this.__elementArrayBuffer = null;
        this.__vertexArrays = new Set();
        this.__vertexArray = null;
        this.__vertexAttribEnabled = new Set();
        this.__defaultVertexArray = { elementArrayBuffer: null, enabled: new Map(), pointers: new Map() };
        this.__textureUnit = 0;
        this.__textureBindings = Array.from({ length: 8 }, () => ({ [0x0DE1]: null, [0x8513]: null }));
        this.__unpackFlipY = false;
        this.__unpackPremultiplyAlpha = false;
        this.__unpackAlignment = 4;
        this.__unpackColorSpaceConversion = 0x9244;
        this.__program = null;
        this.__viewport = [0, 0, canvas.width, canvas.height];
        this.__scissorBox = [0, 0, canvas.width, canvas.height];
        Object.assign(this, {
            // WebGL 1 enums. Keeping the public table explicit avoids the dangerous
            // fallback of treating an unknown constant as zero.
            COLOR_BUFFER_BIT: 0x4000, DEPTH_BUFFER_BIT: 0x100, STENCIL_BUFFER_BIT: 0x400,
            SCISSOR_TEST: 0x0C11, DEPTH_TEST: 0x0B71, CULL_FACE: 0x0B44, BLEND: 0x0BE2,
            DITHER: 0x0BD0, STENCIL_TEST: 0x0B90, POLYGON_OFFSET_FILL: 0x8037,
            SAMPLE_ALPHA_TO_COVERAGE: 0x809E, SAMPLE_COVERAGE: 0x80A0,
            VERSION: 0x1F02, VENDOR: 0x1F00, RENDERER: 0x1F01, EXTENSIONS: 0x1F03,
            SHADING_LANGUAGE_VERSION: 0x8B8C, CURRENT_PROGRAM: 0x8B8D,
            ARRAY_BUFFER: 0x8892, ELEMENT_ARRAY_BUFFER: 0x8893, STATIC_DRAW: 0x88E4,
            STREAM_DRAW: 0x88E0, DYNAMIC_DRAW: 0x88E8,
            ARRAY_BUFFER_BINDING: 0x8894, ELEMENT_ARRAY_BUFFER_BINDING: 0x8895,
            VERTEX_ARRAY_BINDING: 0x85B5,
            TRIANGLES: 0x0004, TRIANGLE_STRIP: 0x0005, TRIANGLE_FAN: 0x0006, POINTS: 0x0000,
            LINES: 0x0001, LINE_STRIP: 0x0003, LINE_LOOP: 0x0002,
            BYTE: 0x1400, UNSIGNED_BYTE: 0x1401, SHORT: 0x1402, UNSIGNED_SHORT: 0x1403,
            INT: 0x1404, UNSIGNED_INT: 0x1405, FLOAT: 0x1406, HALF_FLOAT: 0x140B,
            NO_ERROR: 0, INVALID_ENUM: 0x0500, INVALID_VALUE: 0x0501, INVALID_OPERATION: 0x0502,
            OUT_OF_MEMORY: 0x0505, CONTEXT_LOST_WEBGL: 0x9242,
            BUFFER_SIZE: 0x8764, BUFFER_USAGE: 0x8765, DYNAMIC_DRAW: 0x88E8, STREAM_DRAW: 0x88E0,
            ZERO: 0, ONE: 1, SRC_COLOR: 0x0300, ONE_MINUS_SRC_COLOR: 0x0301,
            SRC_ALPHA: 0x0302, ONE_MINUS_SRC_ALPHA: 0x0303, DST_ALPHA: 0x0304,
            ONE_MINUS_DST_ALPHA: 0x0305, DST_COLOR: 0x0306, ONE_MINUS_DST_COLOR: 0x0307,
            SRC_ALPHA_SATURATE: 0x0308, CONSTANT_COLOR: 0x8001, ONE_MINUS_CONSTANT_COLOR: 0x8002,
            CONSTANT_ALPHA: 0x8003, ONE_MINUS_CONSTANT_ALPHA: 0x8004, BLEND_COLOR: 0x8005,
            BLEND_EQUATION: 0x8009, BLEND_EQUATION_RGB: 0x8009, BLEND_EQUATION_ALPHA: 0x883D,
            BLEND_DST_RGB: 0x80C8, BLEND_SRC_RGB: 0x80C9, BLEND_DST_ALPHA: 0x80CA, BLEND_SRC_ALPHA: 0x80CB,
            FUNC_ADD: 0x8006, FUNC_SUBTRACT: 0x800A, FUNC_REVERSE_SUBTRACT: 0x800B,
            NEVER: 0x0200, LESS: 0x0201, EQUAL: 0x0202, LEQUAL: 0x0203, GREATER: 0x0204,
            NOTEQUAL: 0x0205, GEQUAL: 0x0206, ALWAYS: 0x0207,
            FRONT: 0x0404, BACK: 0x0405, FRONT_AND_BACK: 0x0408, CW: 0x0900, CCW: 0x0901,
            KEEP: 0x1E00, REPLACE: 0x1E01, INCR: 0x1E02, DECR: 0x1E03, INVERT: 0x150A,
            INCR_WRAP: 0x8507, DECR_WRAP: 0x8508,
            VIEWPORT: 0x0BA2, SCISSOR_BOX: 0x0C10, COLOR_CLEAR_VALUE: 0x0C22,
            COLOR_WRITEMASK: 0x0C23, CULL_FACE_MODE: 0x0B45, FRONT_FACE: 0x0B46,
            DEPTH_RANGE: 0x0B70, DEPTH_WRITEMASK: 0x0B72, DEPTH_CLEAR_VALUE: 0x0B73,
            DEPTH_FUNC: 0x0B74, STENCIL_CLEAR_VALUE: 0x0B91, STENCIL_FUNC: 0x0B92,
            STENCIL_FAIL: 0x0B94, STENCIL_PASS_DEPTH_FAIL: 0x0B95, STENCIL_PASS_DEPTH_PASS: 0x0B96,
            STENCIL_REF: 0x0B97, STENCIL_VALUE_MASK: 0x0B93, STENCIL_WRITEMASK: 0x0B98,
            STENCIL_BACK_FUNC: 0x8800, STENCIL_BACK_FAIL: 0x8801, STENCIL_BACK_PASS_DEPTH_FAIL: 0x8802,
            STENCIL_BACK_PASS_DEPTH_PASS: 0x8803, STENCIL_BACK_REF: 0x8CA3,
            STENCIL_BACK_VALUE_MASK: 0x8CA4, STENCIL_BACK_WRITEMASK: 0x8CA5,
            LINE_WIDTH: 0x0B21, ALIASED_POINT_SIZE_RANGE: 0x846D, ALIASED_LINE_WIDTH_RANGE: 0x846E,
            POLYGON_OFFSET_UNITS: 0x2A00, POLYGON_OFFSET_FACTOR: 0x8038,
            PACK_ALIGNMENT: 0x0D05, UNPACK_ALIGNMENT: 0x0CF5, SAMPLE_BUFFERS: 0x80A8,
            SAMPLES: 0x80A9, SAMPLE_COVERAGE_VALUE: 0x80AA, SAMPLE_COVERAGE_INVERT: 0x80AB,
            SUBPIXEL_BITS: 0x0D50, RED_BITS: 0x0D52, GREEN_BITS: 0x0D53, BLUE_BITS: 0x0D54,
            ALPHA_BITS: 0x0D55, DEPTH_BITS: 0x0D56, STENCIL_BITS: 0x0D57,
            DONT_CARE: 0x1100, FASTEST: 0x1101, NICEST: 0x1102, GENERATE_MIPMAP_HINT: 0x8192,
            DEPTH_COMPONENT: 0x1902, DEPTH_COMPONENT16: 0x81A5, ALPHA: 0x1906, RGB: 0x1907, RGBA: 0x1908,
            RGBA8: 0x8058, RGBA16F: 0x881A, RGBA32F: 0x8814,
            LUMINANCE: 0x1909, LUMINANCE_ALPHA: 0x190A,
            UNSIGNED_SHORT_4_4_4_4: 0x8033, UNSIGNED_SHORT_5_5_5_1: 0x8034, UNSIGNED_SHORT_5_6_5: 0x8363,
            LOW_FLOAT: 0x8DF0, MEDIUM_FLOAT: 0x8DF1, HIGH_FLOAT: 0x8DF2,
            LOW_INT: 0x8DF3, MEDIUM_INT: 0x8DF4, HIGH_INT: 0x8DF5,
            MAX_TEXTURE_SIZE: 0x0D33, MAX_CUBE_MAP_TEXTURE_SIZE: 0x851C, MAX_TEXTURE_IMAGE_UNITS: 0x8872,
            MAX_COMBINED_TEXTURE_IMAGE_UNITS: 0x8B4D, MAX_VARYING_VECTORS: 0x8DFC,
            MAX_VERTEX_UNIFORM_VECTORS: 0x8DFB, MAX_FRAGMENT_UNIFORM_VECTORS: 0x8DFD,
            MAX_VERTEX_TEXTURE_IMAGE_UNITS: 0x8B4C, MAX_RENDERBUFFER_SIZE: 0x84E8,
            VERTEX_SHADER: 0x8B31, FRAGMENT_SHADER: 0x8B30, COMPILE_STATUS: 0x8B81,
            LINK_STATUS: 0x8B82, ACTIVE_ATTRIBUTES: 0x8B89, ACTIVE_UNIFORMS: 0x8B86,
            SHADER_TYPE: 0x8B4F, DELETE_STATUS: 0x8B80, ATTACHED_SHADERS: 0x8B85,
            VALIDATE_STATUS: 0x8B83, INFO_LOG_LENGTH: 0x8B84, SHADER_SOURCE_LENGTH: 0x8B88,
            SHADER_COMPILER: 0x8DFA, IMPLEMENTATION_COLOR_READ_FORMAT: 0x8B9B,
            IMPLEMENTATION_COLOR_READ_TYPE: 0x8B9A,
            MAX_VERTEX_ATTRIBS: 0x8869, MAX_VIEWPORT_DIMS: 0x0D3A, SCISSOR_BOX: 0x0C10,
            VERTEX_ATTRIB_ARRAY_ENABLED: 0x8622, VERTEX_ATTRIB_ARRAY_SIZE: 0x8623,
            VERTEX_ATTRIB_ARRAY_STRIDE: 0x8624, VERTEX_ATTRIB_ARRAY_TYPE: 0x8625,
            VERTEX_ATTRIB_ARRAY_NORMALIZED: 0x886A, VERTEX_ATTRIB_ARRAY_POINTER: 0x8645,
            VERTEX_ATTRIB_ARRAY_BUFFER_BINDING: 0x889F, CURRENT_VERTEX_ATTRIB: 0x8626,
            FLOAT_VEC2: 0x8B50, FLOAT_VEC3: 0x8B51, FLOAT_VEC4: 0x8B52,
            INT_VEC2: 0x8B53, INT_VEC3: 0x8B54, INT_VEC4: 0x8B55,
            BOOL: 0x8B56, BOOL_VEC2: 0x8B57, BOOL_VEC3: 0x8B58, BOOL_VEC4: 0x8B59,
            FLOAT_MAT2: 0x8B5A, FLOAT_MAT3: 0x8B5B, FLOAT_MAT4: 0x8B5C,
            SAMPLER_2D: 0x8B5E, SAMPLER_CUBE: 0x8B60,
            TEXTURE_2D: 0x0DE1, TEXTURE_CUBE_MAP: 0x8513, TEXTURE_BINDING_2D: 0x8069,
            TEXTURE_BINDING_CUBE_MAP: 0x8514, TEXTURE_CUBE_MAP_POSITIVE_X: 0x8515,
            TEXTURE_CUBE_MAP_NEGATIVE_X: 0x8516, TEXTURE_CUBE_MAP_POSITIVE_Y: 0x8517,
            TEXTURE_CUBE_MAP_NEGATIVE_Y: 0x8518, TEXTURE_CUBE_MAP_POSITIVE_Z: 0x8519,
            TEXTURE_CUBE_MAP_NEGATIVE_Z: 0x851A, TEXTURE_WIDTH: 0x1000, TEXTURE_HEIGHT: 0x1001,
            TEXTURE_MAG_FILTER: 0x2800, TEXTURE_MIN_FILTER: 0x2801, TEXTURE_WRAP_S: 0x2802,
            TEXTURE_WRAP_T: 0x2803, ACTIVE_TEXTURE: 0x84E0, TEXTURE0: 0x84C0,
            REPEAT: 0x2901, CLAMP_TO_EDGE: 0x812F, MIRRORED_REPEAT: 0x8370,
            NEAREST: 0x2600, LINEAR: 0x2601, NEAREST_MIPMAP_NEAREST: 0x2700,
            LINEAR_MIPMAP_NEAREST: 0x2701, NEAREST_MIPMAP_LINEAR: 0x2702, LINEAR_MIPMAP_LINEAR: 0x2703,
            GENERATE_MIPMAP: 0x8191,
            FRAMEBUFFER: 0x8D40, RENDERBUFFER: 0x8D41, COLOR_ATTACHMENT0: 0x8CE0,
            DEPTH_ATTACHMENT: 0x8D00, STENCIL_ATTACHMENT: 0x8D20, DEPTH_STENCIL_ATTACHMENT: 0x821A,
            NONE: 0, FRAMEBUFFER_COMPLETE: 0x8CD5, FRAMEBUFFER_INCOMPLETE_ATTACHMENT: 0x8CD6,
            FRAMEBUFFER_INCOMPLETE_MISSING_ATTACHMENT: 0x8CD7,
            FRAMEBUFFER_INCOMPLETE_DIMENSIONS: 0x8CD9, FRAMEBUFFER_UNSUPPORTED: 0x8CDD,
            FRAMEBUFFER_BINDING: 0x8CA6, RENDERBUFFER_BINDING: 0x8CA7,
            FRAMEBUFFER_ATTACHMENT_OBJECT_TYPE: 0x8CD0, FRAMEBUFFER_ATTACHMENT_OBJECT_NAME: 0x8CD1,
            FRAMEBUFFER_ATTACHMENT_TEXTURE_LEVEL: 0x8CD2, FRAMEBUFFER_ATTACHMENT_TEXTURE_CUBE_MAP_FACE: 0x8CD3,
            RENDERBUFFER_WIDTH: 0x8D42, RENDERBUFFER_HEIGHT: 0x8D43, RENDERBUFFER_INTERNAL_FORMAT: 0x8D44,
            STENCIL_INDEX8: 0x8D48, DEPTH_STENCIL: 0x84F9, UNSIGNED_INT_24_8: 0x84FA,
            DEPTH24_STENCIL8: 0x88F0,
            UNPACK_FLIP_Y_WEBGL: 0x9240, UNPACK_PREMULTIPLY_ALPHA_WEBGL: 0x9241,
            UNPACK_COLORSPACE_CONVERSION_WEBGL: 0x9243, BROWSER_DEFAULT_WEBGL: 0x9244,
        });
        return new Proxy(this, {
            get(target, property, receiver) {
                if (property in target || typeof property === 'symbol') return Reflect.get(target, property, receiver);
                if (/^(?:[A-Z][A-Z0-9_]*)$/.test(String(property))) return 0;
                return () => {
                    const error = new Error(`WebGL method '${String(property)}' is not implemented yet`);
                    error.name = 'NotSupportedError'; throw error;
                };
            },
        });
    }
    get drawingBufferWidth() { return this.canvas.width; }
    get drawingBufferHeight() { return this.canvas.height; }
    clearColor(red, green, blue, alpha) { __rw_webgl_clear_color(this.__handle, Number(red), Number(green), Number(blue), Number(alpha)); }
    colorMask(red, green, blue, alpha) { __rw_webgl_color_mask(this.__handle, !!red, !!green, !!blue, !!alpha); }
    scissor(x, y, width, height) {
        const values = [Number(x) | 0, Number(y) | 0, Number(width) | 0, Number(height) | 0];
        if (__rw_webgl_scissor(this.__handle, ...values)) this.__scissorBox = values;
        else this.__setError(this.INVALID_VALUE);
    }
    viewport(x, y, width, height) {
        const values = [Number(x) | 0, Number(y) | 0, Number(width) | 0, Number(height) | 0];
        if (!__rw_webgl_viewport(this.__handle, ...values)) { this.__setError(this.INVALID_VALUE); return; }
        this.__viewport = values;
    }
    enable(capability) {
        const capabilities = [this.SCISSOR_TEST, this.BLEND, this.DEPTH_TEST, this.CULL_FACE,
            this.STENCIL_TEST, this.POLYGON_OFFSET_FILL, this.SAMPLE_ALPHA_TO_COVERAGE,
            this.SAMPLE_COVERAGE, this.DITHER];
        if (!capabilities.includes(capability)) { this.__setError(this.INVALID_ENUM); return; }
        this.__enabled.add(capability);
        if (capability === this.SCISSOR_TEST) __rw_webgl_enable_scissor(this.__handle, true);
        if (capability === this.BLEND) __rw_webgl_enable_blend(this.__handle, true);
        if (capability === this.DEPTH_TEST) __rw_webgl_enable_depth(this.__handle, true);
        if (capability === this.CULL_FACE) __rw_webgl_enable_cull(this.__handle, true);
        if (capability === this.STENCIL_TEST) __rw_webgl_enable_stencil(this.__handle, true);
    }
    disable(capability) {
        const capabilities = [this.SCISSOR_TEST, this.BLEND, this.DEPTH_TEST, this.CULL_FACE,
            this.STENCIL_TEST, this.POLYGON_OFFSET_FILL, this.SAMPLE_ALPHA_TO_COVERAGE,
            this.SAMPLE_COVERAGE, this.DITHER];
        if (!capabilities.includes(capability)) { this.__setError(this.INVALID_ENUM); return; }
        this.__enabled.delete(capability);
        if (capability === this.SCISSOR_TEST) __rw_webgl_enable_scissor(this.__handle, false);
        if (capability === this.BLEND) __rw_webgl_enable_blend(this.__handle, false);
        if (capability === this.DEPTH_TEST) __rw_webgl_enable_depth(this.__handle, false);
        if (capability === this.CULL_FACE) __rw_webgl_enable_cull(this.__handle, false);
        if (capability === this.STENCIL_TEST) __rw_webgl_enable_stencil(this.__handle, false);
    }
    isEnabled(capability) { return this.__enabled.has(capability); }
    __setError(error, operation = '') {
        if (this.__error === this.NO_ERROR) this.__error = error;
        if (operation) {
            const failures = globalThis.__rw_webgl_failures ||= [];
            if (failures.length < 128) failures.push(`${operation} -> 0x${(error >>> 0).toString(16)}`);
        }
    }
    __setGlslUniform(location, values) {
        if (!location || location.__programId === undefined) return false;
        if (!__rw_webgl_glsl_uniform(this.__handle, location.__programId, location.__index, location.__type, values.map(Number))) {
            this.__setError(this.INVALID_OPERATION);
        }
        return true;
    }
    __invalidateGlslProgram(program) {
        if (program?.__nagaId) {
            __rw_webgl_glsl_delete_program(this.__handle, program.__nagaId);
            program.__nagaId = 0;
            program.__reflection = null;
        }
    }
    blendFunc(source, destination) {
        if (!__rw_webgl_blend_func(this.__handle, source >>> 0, destination >>> 0)) this.__setError(this.INVALID_ENUM);
    }
    blendEquation(mode) {
        if (!__rw_webgl_blend_equation(this.__handle, mode >>> 0)) this.__setError(this.INVALID_ENUM);
    }
    blendEquationSeparate(modeRGB, modeAlpha) {
        if (!__rw_webgl_blend_equation_separate(this.__handle, modeRGB >>> 0, modeAlpha >>> 0)) this.__setError(this.INVALID_ENUM);
    }
    blendFuncSeparate(sourceRGB, destinationRGB, sourceAlpha, destinationAlpha) {
        if (!__rw_webgl_blend_func_separate(
            this.__handle, sourceRGB >>> 0, destinationRGB >>> 0,
            sourceAlpha >>> 0, destinationAlpha >>> 0)) {
            this.__setError(this.INVALID_ENUM); return;
        }
    }
    blendColor(red, green, blue, alpha) {
        __rw_webgl_blend_color(this.__handle, [red, green, blue, alpha].map(Number));
    }
    depthFunc(comparison) {
        if (!__rw_webgl_depth_func(this.__handle, Number(comparison) >>> 0)) this.__setError(this.INVALID_ENUM);
    }
    depthMask(enabled) { __rw_webgl_depth_mask(this.__handle, !!enabled); }
    clearDepth(depth) {
        if (!__rw_webgl_clear_depth(this.__handle, Number(depth))) this.__setError(this.INVALID_VALUE);
    }
    clearStencil(value) { __rw_webgl_clear_stencil(this.__handle, Number(value) | 0); }
    stencilFunc(comparison, reference, mask) { this.stencilFuncSeparate(this.FRONT_AND_BACK, comparison, reference, mask); }
    stencilFuncSeparate(face, comparison, reference, mask) {
        if (!__rw_webgl_stencil_func(this.__handle, face >>> 0, comparison >>> 0, reference | 0, mask >>> 0)) this.__setError(this.INVALID_ENUM);
    }
    stencilMask(mask) { this.stencilMaskSeparate(this.FRONT_AND_BACK, mask); }
    stencilMaskSeparate(face, mask) {
        if (!__rw_webgl_stencil_mask(this.__handle, face >>> 0, mask >>> 0)) this.__setError(this.INVALID_ENUM);
    }
    stencilOp(fail, depthFail, pass) { this.stencilOpSeparate(this.FRONT_AND_BACK, fail, depthFail, pass); }
    stencilOpSeparate(face, fail, depthFail, pass) {
        if (!__rw_webgl_stencil_op(this.__handle, face >>> 0, fail >>> 0, depthFail >>> 0, pass >>> 0)) this.__setError(this.INVALID_ENUM);
    }
    cullFace(mode) {
        if (!__rw_webgl_cull_face(this.__handle, Number(mode) >>> 0)) this.__setError(this.INVALID_ENUM);
    }
    frontFace(mode) {
        if (!__rw_webgl_front_face(this.__handle, Number(mode) >>> 0)) this.__setError(this.INVALID_ENUM);
    }
    lineWidth() {}
    polygonOffset() {}
    pixelStorei(name, value) {
        name >>>= 0; value |= 0;
        if (name === this.UNPACK_FLIP_Y_WEBGL) { this.__unpackFlipY = !!value; return; }
        if (name === this.UNPACK_PREMULTIPLY_ALPHA_WEBGL) { this.__unpackPremultiplyAlpha = !!value; return; }
        if (name === this.UNPACK_ALIGNMENT) {
            if ([1, 2, 4, 8].includes(value)) { this.__unpackAlignment = value; return; }
            this.__setError(this.INVALID_VALUE); return;
        }
        if (name === this.UNPACK_COLORSPACE_CONVERSION_WEBGL) {
            if (value === this.NONE || value === this.BROWSER_DEFAULT_WEBGL) { this.__unpackColorSpaceConversion = value; return; }
            this.__setError(this.INVALID_ENUM); return;
        }
        this.__setError(this.INVALID_ENUM);
    }
    createFramebuffer() {
        const id = __rw_webgl_create_framebuffer(this.__handle);
        if (!id) { this.__setError(this.OUT_OF_MEMORY); return null; }
        const framebuffer = new __RWWebGLFramebuffer(id);
        this.__framebuffers.set(id, framebuffer);
        return framebuffer;
    }
    deleteFramebuffer(framebuffer) {
        if (!(framebuffer instanceof __RWWebGLFramebuffer)) return;
        __rw_webgl_delete_framebuffer(this.__handle, framebuffer.__id);
        this.__framebuffers.delete(framebuffer.__id);
        if (this.__framebuffer === framebuffer) this.__framebuffer = null;
    }
    bindFramebuffer(target, framebuffer) {
        if (target !== this.FRAMEBUFFER) { this.__setError(this.INVALID_ENUM); return; }
        if (framebuffer !== null && (!(framebuffer instanceof __RWWebGLFramebuffer) || !this.__framebuffers.has(framebuffer.__id))) {
            this.__setError(this.INVALID_OPERATION); return;
        }
        if (!__rw_webgl_bind_framebuffer(this.__handle, framebuffer ? framebuffer.__id : 0)) {
            this.__setError(this.INVALID_OPERATION); return;
        }
        this.__framebuffer = framebuffer;
    }
    createRenderbuffer() {
        const id = __rw_webgl_create_renderbuffer(this.__handle);
        if (!id) { this.__setError(this.OUT_OF_MEMORY); return null; }
        const renderbuffer = new __RWWebGLRenderbuffer(id);
        this.__renderbuffers.set(id, renderbuffer);
        return renderbuffer;
    }
    deleteRenderbuffer(renderbuffer) {
        if (!(renderbuffer instanceof __RWWebGLRenderbuffer)) return;
        __rw_webgl_delete_renderbuffer(this.__handle, renderbuffer.__id);
        this.__renderbuffers.delete(renderbuffer.__id);
        if (this.__renderbuffer === renderbuffer) this.__renderbuffer = null;
    }
    bindRenderbuffer(target, renderbuffer) {
        if (target !== this.RENDERBUFFER) { this.__setError(this.INVALID_ENUM); return; }
        if (renderbuffer !== null && (!(renderbuffer instanceof __RWWebGLRenderbuffer) || !this.__renderbuffers.has(renderbuffer.__id))) {
            this.__setError(this.INVALID_OPERATION); return;
        }
        if (!__rw_webgl_bind_renderbuffer(this.__handle, renderbuffer ? renderbuffer.__id : 0)) {
            this.__setError(this.INVALID_OPERATION); return;
        }
        this.__renderbuffer = renderbuffer;
    }
    renderbufferStorage(target, internalFormat, width, height) {
        if (target !== this.RENDERBUFFER) { this.__setError(this.INVALID_ENUM); return; }
        if (!this.__renderbuffer) { this.__setError(this.INVALID_OPERATION); return; }
        width |= 0; height |= 0; internalFormat >>>= 0;
        if (width < 0 || height < 0) { this.__setError(this.INVALID_VALUE); return; }
        if (!__rw_webgl_renderbuffer_storage(this.__handle, width, height, internalFormat)) {
            this.__setError(this.INVALID_ENUM);
        }
    }
    framebufferTexture2D(target, attachment, textarget, texture, level) {
        if (target !== this.FRAMEBUFFER || attachment !== this.COLOR_ATTACHMENT0 || textarget !== this.TEXTURE_2D) {
            this.__setError(target !== this.FRAMEBUFFER ? this.INVALID_ENUM : this.INVALID_OPERATION); return;
        }
        if (texture !== null && (!(texture instanceof __RWWebGLTexture) || !this.__textures.has(texture.__id))) {
            this.__setError(this.INVALID_OPERATION); return;
        }
        level |= 0;
        if (level < 0) { this.__setError(this.INVALID_VALUE); return; }
        if (!__rw_webgl_framebuffer_texture_2d(this.__handle, attachment >>> 0, texture ? texture.__id : 0, level)) {
            this.__setError(this.INVALID_OPERATION, `framebufferTexture2D attachment=0x${(attachment >>> 0).toString(16)}`);
        }
    }
    framebufferRenderbuffer(target, attachment, renderbuffertarget, renderbuffer) {
        if (target !== this.FRAMEBUFFER || renderbuffertarget !== this.RENDERBUFFER) {
            this.__setError(this.INVALID_ENUM); return;
        }
        if (renderbuffer !== null && (!(renderbuffer instanceof __RWWebGLRenderbuffer) || !this.__renderbuffers.has(renderbuffer.__id))) {
            this.__setError(this.INVALID_OPERATION); return;
        }
        if (!__rw_webgl_framebuffer_renderbuffer(this.__handle, attachment >>> 0, renderbuffer ? renderbuffer.__id : 0)) {
            this.__setError(this.INVALID_OPERATION);
        }
    }
    checkFramebufferStatus(target) {
        if (target !== this.FRAMEBUFFER) { this.__setError(this.INVALID_ENUM); return 0; }
        return __rw_webgl_check_framebuffer_status(this.__handle);
    }
    clear(mask) { __rw_webgl_clear(this.__handle, Number(mask) >>> 0); }
    getParameter(parameter) {
        if (parameter === this.VERSION) return 'WebGL 1.0 RenderWeave';
        if (parameter === this.VENDOR || parameter === this.RENDERER) return 'RenderWeave';
        if (parameter === this.SHADING_LANGUAGE_VERSION) return 'WebGL GLSL ES 1.0 (not implemented)';
        if (parameter === 0x0BA2) return this.__viewport.slice(); // VIEWPORT
        if (parameter === this.SCISSOR_BOX) return this.__scissorBox.slice();
        if (parameter === this.FRAMEBUFFER_BINDING) return this.__framebuffer;
        if (parameter === this.RENDERBUFFER_BINDING) return this.__renderbuffer;
        if (parameter === this.VERTEX_ARRAY_BINDING) return this.__vertexArray;
        if (parameter === this.ARRAY_BUFFER_BINDING) return this.__arrayBuffer;
        if (parameter === this.ELEMENT_ARRAY_BUFFER_BINDING) return this.__elementArrayBuffer;
        if (parameter === this.MAX_VERTEX_ATTRIBS) return 16;
        if (parameter === this.MAX_VIEWPORT_DIMS) return [16384, 16384];
        if (parameter === this.IMPLEMENTATION_COLOR_READ_FORMAT) return this.RGBA;
        if (parameter === this.IMPLEMENTATION_COLOR_READ_TYPE) return this.UNSIGNED_BYTE;
        if (parameter === this.MAX_TEXTURE_SIZE || parameter === this.MAX_CUBE_MAP_TEXTURE_SIZE) return 4096;
        if (parameter === this.MAX_TEXTURE_IMAGE_UNITS || parameter === this.MAX_COMBINED_TEXTURE_IMAGE_UNITS) return 8;
        if (parameter === this.MAX_VERTEX_TEXTURE_IMAGE_UNITS) return 0;
        if (parameter === this.MAX_VARYING_VECTORS) return 8;
        if (parameter === this.MAX_VERTEX_UNIFORM_VECTORS || parameter === this.MAX_FRAGMENT_UNIFORM_VECTORS) return 256;
        this.__setError(this.INVALID_ENUM);
        return null;
    }
    getExtension() { return null; }
    getSupportedExtensions() { return []; }
    getShaderPrecisionFormat(shaderType, precisionType) {
        if ((shaderType !== this.VERTEX_SHADER && shaderType !== this.FRAGMENT_SHADER) ||
            ![this.LOW_FLOAT, this.MEDIUM_FLOAT, this.HIGH_FLOAT, this.LOW_INT, this.MEDIUM_INT, this.HIGH_INT].includes(precisionType)) {
            this.__setError(this.INVALID_ENUM); return null;
        }
        const integer = precisionType === this.LOW_INT || precisionType === this.MEDIUM_INT || precisionType === this.HIGH_INT;
        const low = precisionType === this.LOW_FLOAT || precisionType === this.LOW_INT;
        const medium = precisionType === this.MEDIUM_FLOAT || precisionType === this.MEDIUM_INT;
        const range = low ? 15 : medium ? 31 : 127;
        return { rangeMin: range, rangeMax: range, precision: integer ? 0 : low ? 8 : medium ? 10 : 23 };
    }
    getContextAttributes() { return { alpha: true, antialias: false, depth: true, stencil: false, premultipliedAlpha: true, preserveDrawingBuffer: true }; }
    isContextLost() { return false; }
    getError() { const error = this.__error; this.__error = this.NO_ERROR; return error; }
    createBuffer() {
        const id = __rw_webgl_create_buffer(this.__handle);
        if (!id) return null;
        const buffer = new __RWWebGLBuffer(id);
        this.__buffers.set(id, buffer);
        return buffer;
    }
    deleteBuffer(buffer) {
        if (!(buffer instanceof __RWWebGLBuffer)) return;
        __rw_webgl_delete_buffer(this.__handle, buffer.__id);
        this.__buffers.delete(buffer.__id);
        if (this.__arrayBuffer === buffer) this.__arrayBuffer = null;
        if (this.__elementArrayBuffer === buffer) this.__elementArrayBuffer = null;
        for (const state of [this.__defaultVertexArray, ...this.__vertexArrays]) {
            if (state.elementArrayBuffer === buffer) state.elementArrayBuffer = null;
            for (const [index, pointer] of state.pointers) {
                if (pointer.buffer === buffer) state.pointers.delete(index);
            }
        }
    }
    bindBuffer(target, buffer) {
        if (target !== this.ARRAY_BUFFER && target !== this.ELEMENT_ARRAY_BUFFER) { this.__setError(this.INVALID_ENUM); return; }
        if (buffer !== null && (!(buffer instanceof __RWWebGLBuffer) || !this.__buffers.has(buffer.__id))) { this.__setError(this.INVALID_OPERATION); return; }
        if (target === this.ARRAY_BUFFER) this.__arrayBuffer = buffer;
        else {
            this.__elementArrayBuffer = buffer;
            this.__currentVertexArrayState().elementArrayBuffer = buffer;
        }
    }
    __currentVertexArrayState() { return this.__vertexArray || this.__defaultVertexArray; }
    createVertexArray() {
        const vertexArray = new __RWWebGLVertexArrayObject();
        this.__vertexArrays.add(vertexArray);
        Object.assign(vertexArray, { __deleted: false, elementArrayBuffer: null, enabled: new Map(), pointers: new Map() });
        return vertexArray;
    }
    deleteVertexArray(vertexArray) {
        if (!(vertexArray instanceof __RWWebGLVertexArrayObject)) {
            this.__setError(this.INVALID_OPERATION);
            return;
        }
        vertexArray.__deleted = true;
        this.__vertexArrays.delete(vertexArray);
        if (this.__vertexArray === vertexArray) this.bindVertexArray(null);
    }
    isVertexArray(vertexArray) {
        return vertexArray instanceof __RWWebGLVertexArrayObject && this.__vertexArrays.has(vertexArray);
    }
    bindVertexArray(vertexArray) {
        if (vertexArray !== null && vertexArray !== undefined && !this.isVertexArray(vertexArray)) {
            this.__setError(this.INVALID_OPERATION);
            return;
        }
        const next = vertexArray || null;
        const state = next || this.__defaultVertexArray;
        this.__vertexArray = next;
        this.__elementArrayBuffer = state.elementArrayBuffer;
        // The native slice tracks one attribute state set. Replay the selected
        // WebGL2 vertex array so renderers may switch layouts between draws.
        for (const index of this.__vertexAttribEnabled) {
            if (!state.enabled.get(index)) __rw_webgl_enable_vertex_attrib(this.__handle, index, false);
        }
        for (const [index, enabled] of state.enabled) {
            __rw_webgl_enable_vertex_attrib(this.__handle, index, !!enabled);
        }
        for (const [index, pointer] of state.pointers) {
            __rw_webgl_vertex_attrib_pointer(this.__handle, [
                index, pointer.size, pointer.type, pointer.normalized, pointer.stride, pointer.offset, pointer.buffer.__id,
            ]);
        }
        this.__vertexAttribEnabled = new Set(state.enabled.keys());
    }
    bufferData(target, data, usage) {
        if (target !== this.ARRAY_BUFFER && target !== this.ELEMENT_ARRAY_BUFFER) { this.__setError(this.INVALID_ENUM); return; }
        if (usage !== this.STATIC_DRAW && usage !== this.DYNAMIC_DRAW && usage !== this.STREAM_DRAW) { this.__setError(this.INVALID_ENUM); return; }
        const buffer = target === this.ARRAY_BUFFER ? this.__arrayBuffer : this.__elementArrayBuffer;
        if (!buffer) { this.__setError(this.INVALID_OPERATION); return; }
        let bytes;
        if (typeof data === 'number') {
            if (!Number.isFinite(data) || data < 0) { this.__setError(this.INVALID_VALUE); return; }
            bytes = new Uint8Array(Math.trunc(data));
        } else if (ArrayBuffer.isView(data)) {
            bytes = new Uint8Array(data.buffer, data.byteOffset, data.byteLength);
        } else if (data instanceof ArrayBuffer) bytes = new Uint8Array(data);
        else throw new TypeError('bufferData expects a typed array, ArrayBuffer or byte length');
        if (!__rw_webgl_buffer_data(this.__handle, buffer.__id, Array.from(bytes))) this.__setError(this.INVALID_VALUE);
        else buffer.__usage = usage;
    }
    bufferSubData(target, offset, data) {
        if (target !== this.ARRAY_BUFFER && target !== this.ELEMENT_ARRAY_BUFFER) { this.__setError(this.INVALID_ENUM); return; }
        const buffer = target === this.ARRAY_BUFFER ? this.__arrayBuffer : this.__elementArrayBuffer;
        if (!buffer || (!ArrayBuffer.isView(data) && !(data instanceof ArrayBuffer))) { this.__setError(this.INVALID_OPERATION); return; }
        offset = Number(offset);
        if (!Number.isInteger(offset) || offset < 0) { this.__setError(this.INVALID_VALUE); return; }
        const bytes = data instanceof ArrayBuffer ? new Uint8Array(data) : new Uint8Array(data.buffer, data.byteOffset, data.byteLength);
        if (!__rw_webgl_buffer_sub_data(this.__handle, buffer.__id, offset, Array.from(bytes))) this.__setError(this.INVALID_VALUE);
    }
    getBufferParameter(target, parameter) {
        if (target !== this.ARRAY_BUFFER && target !== this.ELEMENT_ARRAY_BUFFER) { this.__setError(this.INVALID_ENUM); return null; }
        if (parameter !== this.BUFFER_SIZE && parameter !== this.BUFFER_USAGE) { this.__setError(this.INVALID_ENUM); return null; }
        const buffer = target === this.ARRAY_BUFFER ? this.__arrayBuffer : this.__elementArrayBuffer;
        if (!buffer) return null;
        if (parameter === this.BUFFER_SIZE) {
            const size = __rw_webgl_buffer_size(this.__handle, buffer.__id);
            return size && size.length ? size[0] : null;
        }
        if (parameter === this.BUFFER_USAGE) return buffer.__usage ?? this.STATIC_DRAW;
        return null;
    }
    createTexture() {
        const id = __rw_webgl_create_texture(this.__handle);
        if (!id) return null;
        const texture = new __RWWebGLTexture(id);
        this.__textures.set(id, texture);
        return texture;
    }
    deleteTexture(texture) {
        if (!(texture instanceof __RWWebGLTexture)) return;
        __rw_webgl_delete_texture(this.__handle, texture.__id);
        this.__textures.delete(texture.__id);
        for (const unit of this.__textureBindings) {
            for (const target of [this.TEXTURE_2D, this.TEXTURE_CUBE_MAP]) {
                if (unit[target] === texture) unit[target] = null;
            }
        }
    }
    activeTexture(texture) {
        const unit = Number(texture) - this.TEXTURE0;
        if (!Number.isInteger(unit) || unit < 0 || unit >= this.__textureBindings.length) {
            this.__setError(this.INVALID_ENUM); return;
        }
        this.__textureUnit = unit;
    }
    bindTexture(target, texture) {
        if (target !== this.TEXTURE_2D && target !== this.TEXTURE_CUBE_MAP) {
            this.__setError(this.INVALID_ENUM); return;
        }
        if (texture !== null && (!(texture instanceof __RWWebGLTexture) || !this.__textures.has(texture.__id))) {
            this.__setError(this.INVALID_OPERATION); return;
        }
        this.__textureBindings[this.__textureUnit][target] = texture;
        if (!__rw_webgl_bind_texture(this.__handle, this.__textureUnit, target, texture ? texture.__id : 0)) {
            this.__setError(this.INVALID_OPERATION);
        }
    }
    __boundTextureForUpload(target) {
        if (target === this.TEXTURE_2D) return this.__textureBindings[this.__textureUnit][this.TEXTURE_2D];
        if (target >= this.TEXTURE_CUBE_MAP_POSITIVE_X && target <= this.TEXTURE_CUBE_MAP_NEGATIVE_Z) {
            return this.__textureBindings[this.__textureUnit][this.TEXTURE_CUBE_MAP];
        }
        return undefined;
    }
    texParameteri(target, name, value) {
        if (target !== this.TEXTURE_2D && target !== this.TEXTURE_CUBE_MAP) {
            this.__setError(this.INVALID_ENUM); return;
        }
        const texture = this.__textureBindings[this.__textureUnit][target];
        if (!__rw_webgl_tex_parameter(this.__handle, texture ? texture.__id : 0, name >>> 0, value | 0)) {
            this.__setError(this.INVALID_ENUM);
        }
    }
    texParameterf(target, name, value) { this.texParameteri(target, name, value); }
    texImage2D(...args) {
        if (args.length !== 9 && args.length !== 6) { this.__setError(this.INVALID_OPERATION); return; }
        let [target, level, internalFormat, width, height, border, format, type, pixels] = args;
        if (args.length === 6) {
            pixels = args[5];
            format = args[3];
            type = args[4];
            border = 0;
            let bytes = null;
            if (pixels instanceof __RWImageData) {
                width = pixels.width; height = pixels.height; bytes = new Uint8Array(pixels.data.buffer, pixels.data.byteOffset, pixels.data.byteLength);
            } else if (pixels instanceof __RWCanvasElement || pixels instanceof __RWOffscreenCanvas || pixels instanceof __RWImageBitmap) {
                if (pixels instanceof __RWImageBitmap && pixels.closed) { this.__setError(this.INVALID_OPERATION); return; }
                const surface = pixels.__canvas || pixels;
                width = surface.width; height = surface.height; bytes = new Uint8ClampedArray(__rw_canvas_get_image_data(surface.__handle, 0, 0, width, height));
            } else if (pixels instanceof __RWImageElement || pixels instanceof __RWImage) {
                width = pixels.naturalWidth || pixels.width; height = pixels.naturalHeight || pixels.height;
                bytes = new Uint8ClampedArray(__rw_decoded_image_rgba(pixels.__imageId));
            } else {
                this.__setError(this.INVALID_VALUE); return;
            }
            width |= 0; height |= 0;
            if (width <= 0 || height <= 0 || bytes.length !== width * height * 4) {
                this.__setError(this.INVALID_VALUE); return;
            }
            if (this.__unpackPremultiplyAlpha) {
                bytes = new Uint8ClampedArray(bytes);
                for (let offset = 0; offset < bytes.length; offset += 4) {
                    const alpha = bytes[offset + 3];
                    bytes[offset] = Math.round(bytes[offset] * alpha / 255);
                    bytes[offset + 1] = Math.round(bytes[offset + 1] * alpha / 255);
                    bytes[offset + 2] = Math.round(bytes[offset + 2] * alpha / 255);
                }
            }
            if (this.__unpackFlipY) {
                const flipped = new Uint8Array(bytes.length);
                const stride = width * 4;
                for (let row = 0; row < height; row++) {
                    flipped.set(bytes.subarray(row * stride, (row + 1) * stride), (height - 1 - row) * stride);
                }
                bytes = flipped;
            }
            pixels = bytes;
        }
        target >>>= 0; internalFormat >>>= 0; format >>>= 0; type >>>= 0;
        level |= 0; width |= 0; height |= 0; border |= 0;
        const texture = this.__boundTextureForUpload(target);
        if (texture === undefined) { this.__setError(this.INVALID_ENUM); return; }
        if (!texture) { this.__setError(this.INVALID_OPERATION); return; }
        let bytes;
        if (pixels === null || pixels === undefined || pixels === 0) bytes = [];
        else if (pixels instanceof ArrayBuffer) bytes = Array.from(new Uint8Array(pixels));
        else if (ArrayBuffer.isView(pixels)) bytes = Array.from(new Uint8Array(pixels.buffer, pixels.byteOffset, pixels.byteLength));
        else throw new TypeError('texImage2D expects an ArrayBufferView, ArrayBuffer, ImageData, Image or Canvas');
        if (!__rw_webgl_tex_image_2d(this.__handle, texture.__id,
            [target, level, internalFormat, width, height, border, format, type], bytes)) {
            this.__setError(this.INVALID_VALUE, `texImage2D target=0x${(target >>> 0).toString(16)} format=0x${(internalFormat >>> 0).toString(16)}/${(format >>> 0).toString(16)}/0x${(type >>> 0).toString(16)} ${width}x${height}`);
        }
    }
    generateMipmap(target) {
        if (target !== this.TEXTURE_2D && target !== this.TEXTURE_CUBE_MAP) { this.__setError(this.INVALID_ENUM); return; }
        const texture = this.__textureBindings[this.__textureUnit][target];
        if (!texture || !__rw_webgl_generate_mipmap(this.__handle, texture.__id, target >>> 0)) {
            this.__setError(this.INVALID_OPERATION);
        }
    }
    texImage3D() {
        // Three.js allocates empty WebGL2 3D textures during context setup.
        // Storage for sampled 3D data remains on the explicit WebGL2 gap list.
    }
    texSubImage3D() {
        this.__setError(this.INVALID_OPERATION);
    }
    texStorage2D(target, levels, internalFormat, width, height) {
        target >>>= 0; levels |= 0; internalFormat >>>= 0; width |= 0; height |= 0;
        if (target !== this.TEXTURE_2D) { this.__setError(this.INVALID_ENUM); return; }
        if (levels <= 0 || width < 0 || height < 0) { this.__setError(this.INVALID_VALUE); return; }
        const texture = this.__textureBindings[this.__textureUnit][this.TEXTURE_2D];
        if (!texture) { this.__setError(this.INVALID_OPERATION); return; }
        if (!__rw_webgl_tex_storage_2d(this.__handle, texture.__id, target, levels, internalFormat, width, height)) {
            this.__setError(this.INVALID_VALUE);
        }
    }
    drawBuffers(buffers) {
        // The native framebuffer slice currently exposes one color attachment.
        // Three uses this call with COLOR_ATTACHMENT0 for PMREM targets.
        if (!buffers || buffers.length !== 1 || Number(buffers[0]) !== 0x8CE0) {
            this.__setError(this.INVALID_OPERATION);
        }
    }
    texSubImage2D(...args) {
        if (args.length !== 9 && args.length !== 7) { this.__setError(this.INVALID_OPERATION); return; }
        let target, level, xOffset, yOffset, width, height, format, type, pixels;
        if (args.length === 9) {
            ([target, level, xOffset, yOffset, width, height, format, type, pixels] = args);
        } else {
            ([target, level, xOffset, yOffset, format, type, pixels] = args);
            let bytes;
            if (pixels instanceof __RWImageData) {
                width = pixels.width; height = pixels.height; bytes = new Uint8Array(pixels.data.buffer, pixels.data.byteOffset, pixels.data.byteLength);
            } else if (pixels instanceof __RWCanvasElement || pixels instanceof __RWOffscreenCanvas || pixels instanceof __RWImageBitmap) {
                if (pixels instanceof __RWImageBitmap && pixels.closed) { this.__setError(this.INVALID_OPERATION); return; }
                const surface = pixels.__canvas || pixels;
                width = surface.width; height = surface.height; bytes = new Uint8ClampedArray(__rw_canvas_get_image_data(surface.__handle, 0, 0, width, height));
            } else if (pixels instanceof __RWImageElement || pixels instanceof __RWImage) {
                width = pixels.naturalWidth || pixels.width; height = pixels.naturalHeight || pixels.height;
                bytes = new Uint8ClampedArray(__rw_decoded_image_rgba(pixels.__imageId));
            } else { this.__setError(this.INVALID_VALUE); return; }
            if (width <= 0 || height <= 0 || bytes.length !== width * height * 4) { this.__setError(this.INVALID_VALUE); return; }
            if (this.__unpackPremultiplyAlpha) {
                bytes = new Uint8ClampedArray(bytes);
                for (let offset = 0; offset < bytes.length; offset += 4) {
                    const alpha = bytes[offset + 3];
                    bytes[offset] = Math.round(bytes[offset] * alpha / 255);
                    bytes[offset + 1] = Math.round(bytes[offset + 1] * alpha / 255);
                    bytes[offset + 2] = Math.round(bytes[offset + 2] * alpha / 255);
                }
            }
            if (this.__unpackFlipY) {
                const flipped = new Uint8Array(bytes.length), stride = width * 4;
                for (let row = 0; row < height; row++) flipped.set(bytes.subarray(row * stride, (row + 1) * stride), (height - 1 - row) * stride);
                bytes = flipped;
            }
            pixels = bytes;
        }
        target >>>= 0; format >>>= 0; type >>>= 0;
        level |= 0; xOffset |= 0; yOffset |= 0; width |= 0; height |= 0;
        const texture = this.__boundTextureForUpload(target);
        if (texture === undefined) { this.__setError(this.INVALID_ENUM); return; }
        if (!texture) { this.__setError(this.INVALID_OPERATION); return; }
        if (format !== this.RGBA || type !== this.UNSIGNED_BYTE) { this.__setError(this.INVALID_ENUM); return; }
        let bytes;
        if (pixels instanceof ArrayBuffer) bytes = Array.from(new Uint8Array(pixels));
        else if (ArrayBuffer.isView(pixels)) bytes = Array.from(new Uint8Array(pixels.buffer, pixels.byteOffset, pixels.byteLength));
        else throw new TypeError('texSubImage2D expects typed pixels, ImageData, Image or Canvas');
        if (!__rw_webgl_tex_sub_image_2d(this.__handle, texture.__id,
            [target, level, xOffset, yOffset, width, height, format, type], bytes)) {
            this.__setError(this.INVALID_VALUE);
        }
    }
    vertexAttribPointer(index, size, type, normalized, stride, offset) {
        const buffer = this.__arrayBuffer;
        if (!buffer) { this.__setError(this.INVALID_OPERATION); return; }
        if (!__rw_webgl_vertex_attrib_pointer(this.__handle, [index | 0, size | 0, type >>> 0, normalized ? 1 : 0, stride | 0, offset | 0, buffer.__id])) {
            this.__setError(this.INVALID_VALUE);
        } else {
            this.__currentVertexArrayState().pointers.set(index | 0, {
                buffer, size: size | 0, type: type >>> 0, normalized: normalized ? 1 : 0, stride: stride | 0, offset: offset | 0,
            });
        }
    }
    enableVertexAttribArray(index) {
        index |= 0;
        if (!__rw_webgl_enable_vertex_attrib(this.__handle, index, true)) this.__setError(this.INVALID_VALUE);
        else {
            this.__enabledVertexAttrib(index, true);
        }
    }
    disableVertexAttribArray(index) {
        index |= 0;
        if (!__rw_webgl_enable_vertex_attrib(this.__handle, index, false)) this.__setError(this.INVALID_VALUE);
        else {
            this.__enabledVertexAttrib(index, false);
        }
    }
    __enabledVertexAttrib(index, enabled) {
        const state = this.__currentVertexArrayState();
        if (enabled) state.enabled.set(index, true); else state.enabled.delete(index);
        if (enabled) this.__vertexAttribEnabled.add(index); else this.__vertexAttribEnabled.delete(index);
    }
    vertexAttrib4f(index, x, y, z, w) {
        if (!__rw_webgl_vertex_attrib_constant(this.__handle, index | 0, Number(x), Number(y), Number(z), Number(w))) this.__setError(this.INVALID_VALUE);
    }
    vertexAttrib1f(index, x) { this.vertexAttrib4f(index, x, 0, 0, 1); }
    vertexAttrib2f(index, x, y) { this.vertexAttrib4f(index, x, y, 0, 1); }
    vertexAttrib3f(index, x, y, z) { this.vertexAttrib4f(index, x, y, z, 1); }
    vertexAttrib1fv(index, value) { this.vertexAttrib1f(index, value[0]); }
    vertexAttrib2fv(index, value) { this.vertexAttrib2f(index, value[0], value[1]); }
    vertexAttrib3fv(index, value) { this.vertexAttrib3f(index, value[0], value[1], value[2]); }
    vertexAttrib4fv(index, value) { this.vertexAttrib4f(index, value[0], value[1], value[2], value[3]); }
    createShader(type) {
        if (type !== this.VERTEX_SHADER && type !== this.FRAGMENT_SHADER) { this.__setError(this.INVALID_ENUM); return null; }
        return new __RWWebGLShader(type);
    }
    shaderSource(shader, source) {
        if (!(shader instanceof __RWWebGLShader)) { this.__setError(this.INVALID_OPERATION); return; }
        shader.__source = String(source);
        shader.__compiled = false;
        shader.__descriptor = null;
        shader.__log = '';
    }
    compileShader(shader) {
        if (!(shader instanceof __RWWebGLShader)) { this.__setError(this.INVALID_OPERATION); return; }
        const descriptor = __rw_compile_simple_shader(shader);
        const compiled = __rw_webgl_glsl_compile(this.__handle, shader.__nagaId, shader.__type, shader.__source);
        shader.__nagaId = Number(compiled[1]) || 0;
        const glslCompiled = compiled[0] === '1';
        shader.__compiled = descriptor !== null || glslCompiled;
        shader.__descriptor = descriptor;
        shader.__log = descriptor ? '' : compiled[2];
    }
    getShaderParameter(shader, parameter) {
        if (parameter === this.SHADER_TYPE) return shader?.__type ?? null;
        if (parameter === this.DELETE_STATUS) return !!shader?.__deleted;
        if (parameter !== this.COMPILE_STATUS) { this.__setError(this.INVALID_ENUM); return null; }
        return !!shader?.__compiled;
    }
    getShaderInfoLog(shader) { return shader?.__log || ''; }
    getShaderSource(shader) { return shader instanceof __RWWebGLShader ? shader.__source : null; }
    deleteShader(shader) {
        if (!(shader instanceof __RWWebGLShader)) return;
        if (shader.__nagaId) __rw_webgl_glsl_delete_shader(this.__handle, shader.__nagaId);
        shader.__compiled = false; shader.__deleted = true; shader.__source = ''; shader.__nagaId = 0;
    }
    createProgram() { return new __RWWebGLProgram(); }
    attachShader(program, shader) {
        if (!(program instanceof __RWWebGLProgram) || !(shader instanceof __RWWebGLShader)) { this.__setError(this.INVALID_OPERATION); return; }
        this.__invalidateGlslProgram(program);
        if (shader.__type === this.VERTEX_SHADER) program.__vertex = shader; else program.__fragment = shader;
        program.__linked = false;
    }
    bindAttribLocation(program, index, name) {
        if (!(program instanceof __RWWebGLProgram)) { this.__setError(this.INVALID_OPERATION); return; }
        this.__invalidateGlslProgram(program);
        program.__bindings.set(String(name), index | 0);
        program.__linked = false;
    }
    linkProgram(program) {
        if (!(program instanceof __RWWebGLProgram)) { this.__setError(this.INVALID_OPERATION); return; }
        if (!program.__vertex?.__compiled || !program.__fragment?.__compiled) { program.__linked = false; return; }
        this.__invalidateGlslProgram(program);
        if (program.__vertex.__nagaId && program.__fragment.__nagaId) {
            const names = [], locations = [];
            for (const [name, location] of program.__bindings) { names.push(name); locations.push(location); }
            const linked = __rw_webgl_glsl_link(this.__handle, program.__vertex.__nagaId, program.__fragment.__nagaId, names, locations);
            program.__linked = linked[0] === '1';
            program.__log = linked[2] || '';
            if (program.__linked) {
                program.__nagaId = Number(linked[1]) || 0;
                program.__reflection = JSON.parse(linked[3]);
            }
            return;
        }
        program.__linked = true;
        program.__attribute = program.__bindings.get(program.__vertex.__descriptor.attribute) ?? 0;
        program.__offset = program.__vertex.__descriptor.offset ? (program.__bindings.get(program.__vertex.__descriptor.offset) ?? 10) : null;
        program.__color = program.__fragment.__descriptor.color ? (program.__bindings.get(program.__fragment.__descriptor.color) ?? 11) : null;
        program.__literal = program.__fragment.__descriptor.literal;
        program.__matrix = program.__vertex.__descriptor.matrix ? (program.__bindings.get(program.__vertex.__descriptor.matrix) ?? 12) : null;
        program.__log = '';
    }
    getProgramParameter(program, parameter) {
        if (parameter === this.LINK_STATUS) return !!program?.__linked;
        if (parameter === this.ACTIVE_ATTRIBUTES) return program?.__linked ? (program.__reflection ? program.__reflection.attributes.length : 1) : 0;
        if (parameter === this.ACTIVE_UNIFORMS) return program?.__linked ? (program.__reflection ? program.__reflection.uniforms.length : (program.__offset ? 1 : 0) + (program.__matrix ? 1 : 0) + (program.__color ? 1 : 0)) : 0;
        if (parameter === this.VALIDATE_STATUS) return !!program?.__validated;
        if (parameter === this.DELETE_STATUS) return !!program?.__deleted;
        if (parameter === this.ATTACHED_SHADERS) return program?.__linked ? [program.__vertex, program.__fragment].filter(Boolean).length : 0;
        this.__setError(this.INVALID_ENUM);
        return null;
    }
    getProgramInfoLog(program) { return program?.__log || ''; }
    getAttachedShaders(program) {
        if (!(program instanceof __RWWebGLProgram)) return null;
        return [program.__vertex, program.__fragment].filter(Boolean);
    }
    validateProgram(program) { if (program instanceof __RWWebGLProgram) program.__validated = program.__linked; }
    isProgram(program) { return program instanceof __RWWebGLProgram && !program.__deleted; }
    isShader(shader) { return shader instanceof __RWWebGLShader && !shader.__deleted; }
    isBuffer(buffer) { return buffer instanceof __RWWebGLBuffer && this.__buffers.has(buffer.__id); }
    isFramebuffer(framebuffer) { return framebuffer instanceof __RWWebGLFramebuffer && this.__framebuffers.has(framebuffer.__id); }
    isRenderbuffer(renderbuffer) { return renderbuffer instanceof __RWWebGLRenderbuffer && this.__renderbuffers.has(renderbuffer.__id); }
    getActiveAttrib(program, index) {
        if (program?.__reflection) {
            const entry = program.__reflection.attributes[index];
            return entry ? { name: entry.name, size: 1, type: __rw_gl_type_enum(entry.type) } : null;
        }
        if (!program?.__linked || index !== 0) return null;
        return { name: program.__vertex.__descriptor.attribute, size: 1, type: this.FLOAT_VEC2 };
    }
    getActiveUniform(program, index) {
        if (!program?.__linked || index < 0 || index >= this.getProgramParameter(program, this.ACTIVE_UNIFORMS)) return null;
        if (program.__reflection) {
            const entry = program.__reflection.uniforms[index];
            return entry ? { name: entry.name, size: entry.size || 1, type: __rw_gl_type_enum(entry.type & 0xff) } : null;
        }
        const entries = [];
        if (program.__vertex.__descriptor.offset) entries.push({ name: program.__vertex.__descriptor.offset, size: 1, type: this.FLOAT_VEC2 });
        if (program.__vertex.__descriptor.matrix) entries.push({ name: program.__vertex.__descriptor.matrix, size: 1, type: this.FLOAT_MAT4 });
        if (program.__fragment.__descriptor.color) entries.push({ name: program.__fragment.__descriptor.color, size: 1, type: program.__fragment.__descriptor.rgb ? this.FLOAT_VEC3 : this.FLOAT_VEC4 });
        return entries[index] || null;
    }
    useProgram(program) {
        if (program === null) { this.__program = null; return; }
        if (!(program instanceof __RWWebGLProgram) || !program.__linked) { this.__setError(this.INVALID_OPERATION); return; }
        this.__program = program;
    }
    deleteProgram(program) {
        if (!program) return;
        this.__invalidateGlslProgram(program);
        program.__linked = false; program.__deleted = true; if (this.__program === program) this.__program = null;
    }
    detachShader(program, shader) {
        if (!(program instanceof __RWWebGLProgram) || !(shader instanceof __RWWebGLShader)) { this.__setError(this.INVALID_OPERATION); return; }
        this.__invalidateGlslProgram(program);
        if (program.__vertex === shader) program.__vertex = null;
        if (program.__fragment === shader) program.__fragment = null;
        program.__linked = false;
    }
    getAttribLocation(program, name) {
        if (!program?.__linked) return -1;
        if (program.__reflection) {
            const entry = program.__reflection.attributes.find(attribute => attribute.name === name);
            return entry ? entry.location : -1;
        }
        return name === program.__vertex.__descriptor.attribute ? program.__attribute : -1;
    }
    getUniformLocation(program, name) {
        if (!program?.__linked) return null;
        if (program.__reflection) {
            const index = program.__reflection.uniforms.findIndex(uniform => uniform.name === name || uniform.name === `${name}[0]`);
            if (index < 0) return null;
            return { __index: index, __programId: program.__nagaId, __type: program.__reflection.uniforms[index].type };
        }
        if (name === program.__vertex.__descriptor.offset) return { __index: program.__offset };
        if (program.__fragment.__descriptor.color && name === program.__fragment.__descriptor.color) return { __index: program.__color };
        if (name === program.__vertex.__descriptor.matrix) return { __index: program.__matrix };
        return null;
    }
    uniform1f(location, x) {
        if (location === null || location === undefined) return;
        if (this.__setGlslUniform(location, [Number(x)])) return;
        this.__setError(this.INVALID_OPERATION);
    }
    uniform1i(location, x) {
        if (location === null || location === undefined) return;
        if (this.__setGlslUniform(location, [Number(x)])) return;
        this.__setError(this.INVALID_OPERATION);
    }
    uniform1ui(location, x) { this.uniform1i(location, x); }
    uniform1fv(location, value) {
        if (location === null || location === undefined) return;
        if (!this.__setGlslUniform(location, Array.from(value))) this.__setError(this.INVALID_OPERATION);
    }
    uniform1iv(location, value) { this.uniform1fv(location, value); }
    uniform1uiv(location, value) { this.uniform1iv(location, value); }
    uniform2i(location, x, y) {
        if (location === null || location === undefined) return;
        if (this.__setGlslUniform(location, [Number(x), Number(y)])) return;
        this.uniform4f(location, x, y, 0, 0);
    }
    uniform3i(location, x, y, z) {
        if (location === null || location === undefined) return;
        if (this.__setGlslUniform(location, [Number(x), Number(y), Number(z)])) return;
        this.uniform4f(location, x, y, z, 0);
    }
    uniform4i(location, x, y, z, w) { this.uniform4f(location, x, y, z, w); }
    uniform2ui(location, x, y) { this.uniform2i(location, x, y); }
    uniform3ui(location, x, y, z) { this.uniform3i(location, x, y, z); }
    uniform4ui(location, x, y, z, w) { this.uniform4i(location, x, y, z, w); }
    uniform2iv(location, value) {
        if (location === null || location === undefined) return;
        if (this.__setGlslUniform(location, Array.from(value))) return;
        this.uniform2i(location, value[0], value[1]);
    }
    uniform3iv(location, value) {
        if (location === null || location === undefined) return;
        if (this.__setGlslUniform(location, Array.from(value))) return;
        this.uniform3i(location, value[0], value[1], value[2]);
    }
    uniform4iv(location, value) {
        if (location === null || location === undefined) return;
        if (this.__setGlslUniform(location, Array.from(value))) return;
        this.uniform4i(location, value[0], value[1], value[2], value[3]);
    }
    uniform2uiv(location, value) { this.uniform2iv(location, value); }
    uniform3uiv(location, value) { this.uniform3iv(location, value); }
    uniform4uiv(location, value) { this.uniform4iv(location, value); }
    uniform4f(location, x, y, z, w) {
        if (location === null || location === undefined) return;
        if (this.__setGlslUniform(location, [Number(x), Number(y), Number(z), Number(w)])) return;
        if (!location || !Number.isInteger(location.__index)) { this.__setError(this.INVALID_OPERATION); return; }
        if (!__rw_webgl_uniform4f(this.__handle, location.__index, Number(x), Number(y), Number(z), Number(w))) this.__setError(this.INVALID_VALUE);
    }
    uniform3f(location, x, y, z) {
        if (location === null || location === undefined) return;
        if (this.__setGlslUniform(location, [Number(x), Number(y), Number(z)])) return;
        this.uniform4f(location, x, y, z, 1);
    }
    uniform2fv(location, value) {
        if (location === null || location === undefined) return;
        if (this.__setGlslUniform(location, Array.from(value))) return;
        if (!location || !Number.isInteger(location.__index) || value.length < 2) { this.__setError(this.INVALID_VALUE); return; }
        this.uniform4f(location, Number(value[0]), Number(value[1]), 0, 0);
    }
    uniform2f(location, x, y) {
        if (location === null || location === undefined) return;
        if (this.__setGlslUniform(location, [Number(x), Number(y)])) return;
        this.uniform4f(location, Number(x), Number(y), 0, 0);
    }
    uniform3fv(location, value) {
        if (location === null || location === undefined) return;
        if (this.__setGlslUniform(location, Array.from(value))) return;
        if (!location || !Number.isInteger(location.__index) || value.length < 3) { this.__setError(this.INVALID_VALUE); return; }
        this.uniform4f(location, Number(value[0]), Number(value[1]), Number(value[2]), 1);
    }
    uniform4fv(location, value) {
        if (location === null || location === undefined) return;
        if (this.__setGlslUniform(location, Array.from(value))) return;
        if (!location || !Number.isInteger(location.__index) || value.length < 4) { this.__setError(this.INVALID_VALUE); return; }
        this.uniform4f(location, Number(value[0]), Number(value[1]), Number(value[2]), Number(value[3]));
    }
    uniformMatrix4fv(location, transpose, value) {
        if (location === null || location === undefined) return;
        const kind = (location?.__type ?? 0) >>> 0;
        const base = kind & 0xff;
        const length = kind >>> 8;
        const expected = length > 0 && base >= 16 && base <= 18 ? length * (base === 16 ? 4 : base === 17 ? 9 : 16) : 16;
        if (!location || !Number.isInteger(location.__index) || value.length !== expected) { this.__setError(this.INVALID_VALUE); return; }
        const matrix = Array.from(value, Number);
        if (transpose) {
            const copy = matrix.slice();
            for (let column = 0; column < 4; column++) for (let row = 0; row < 4; row++) matrix[column * 4 + row] = copy[row * 4 + column];
        }
        if (this.__setGlslUniform(location, matrix)) return;
        if (!__rw_webgl_uniform_matrix4fv(this.__handle, location.__index, matrix)) this.__setError(this.INVALID_VALUE);
    }
    __matrixValues(value, size, transpose) {
        if (!value || value.length < size * size) { this.__setError(this.INVALID_VALUE); return null; }
        const matrix = Array.from(value).slice(0, size * size).map(Number);
        if (transpose) {
            const copy = matrix.slice();
            for (let column = 0; column < size; column++) for (let row = 0; row < size; row++) matrix[column * size + row] = copy[row * size + column];
        }
        return matrix;
    }
    uniformMatrix2fv(location, transpose, value) {
        if (location === null || location === undefined) return;
        const matrix = this.__matrixValues(value, 2, transpose);
        if (matrix && !this.__setGlslUniform(location, matrix)) this.__setError(this.INVALID_OPERATION);
    }
    uniformMatrix3fv(location, transpose, value) {
        if (location === null || location === undefined) return;
        const matrix = this.__matrixValues(value, 3, transpose);
        if (matrix && !this.__setGlslUniform(location, matrix)) this.__setError(this.INVALID_OPERATION);
    }
    drawArrays(mode, first, count) {
        if (!this.__program?.__linked) { this.__setError(this.INVALID_OPERATION); return; }
        const p = this.__program;
        first |= 0; count |= 0;
        if (p.__nagaId) {
            if (mode !== this.TRIANGLES && mode !== this.TRIANGLE_STRIP && mode !== this.TRIANGLE_FAN) { this.__setError(this.INVALID_ENUM); return; }
            if (count < 3) return;
            if (!__rw_webgl_glsl_draw(this.__handle, p.__nagaId, [mode >>> 0, first, count, 0, 0, 0])) this.__setError(this.INVALID_OPERATION, `drawArrays mode=${mode >>> 0} first=${first} count=${count}`);
            return;
        }
        if (mode === this.TRIANGLES || mode === this.TRIANGLE_STRIP) {
            if (count < 3) return;
            const steps = mode === this.TRIANGLES ? 1 : count - 2;
            for (let step = 0; step < steps; step++) {
                const start = mode === this.TRIANGLES ? first : first + step;
                if (!__rw_webgl_draw_simple_triangles(this.__handle, [p.__attribute, p.__offset ?? -1, p.__color ?? -1, start, 3, p.__matrix ?? -1], p.__literal || [1, 1, 1, 1])) { this.__setError(this.INVALID_OPERATION); return; }
            }
            return;
        }
        if (mode === this.TRIANGLE_FAN) {
            if (count < 3 || count > 65535) { this.__setError(this.INVALID_VALUE); return; }
            const indices = new Uint16Array((count - 2) * 3);
            for (let index = 0; index < count - 2; index++) {
                indices[index * 3] = first;
                indices[index * 3 + 1] = first + index + 1;
                indices[index * 3 + 2] = first + index + 2;
            }
            const previous = this.__elementArrayBuffer;
            const temporary = this.createBuffer();
            this.bindBuffer(this.ELEMENT_ARRAY_BUFFER, temporary);
            this.bufferData(this.ELEMENT_ARRAY_BUFFER, indices, this.STATIC_DRAW);
            this.drawElements(this.TRIANGLES, indices.length, this.UNSIGNED_SHORT, 0);
            this.bindBuffer(this.ELEMENT_ARRAY_BUFFER, previous);
            this.deleteBuffer(temporary);
            return;
        }
        this.__setError(this.INVALID_ENUM);
    }
    drawElements(mode, count, type, offset) {
        const p = this.__program;
        const indices = this.__elementArrayBuffer;
        if (mode !== this.TRIANGLES || !p?.__linked || !indices) { this.__setError(this.INVALID_OPERATION); return; }
        if (type !== this.UNSIGNED_BYTE && type !== this.UNSIGNED_SHORT) { this.__setError(this.INVALID_ENUM); return; }
        if (p.__nagaId) {
            if (!__rw_webgl_glsl_draw(this.__handle, p.__nagaId, [mode >>> 0, 0, count | 0, type >>> 0, offset | 0, indices.__id])) this.__setError(this.INVALID_OPERATION, `drawElements mode=${mode >>> 0} count=${count | 0}`);
            return;
        }
        if (!__rw_webgl_draw_simple_elements(this.__handle, [p.__attribute, p.__offset ?? -1, p.__color ?? -1, type >>> 0, count | 0, offset | 0, indices.__id, p.__matrix ?? -1], p.__literal || [1, 1, 1, 1])) this.__setError(this.INVALID_OPERATION);
    }
    readPixels(x, y, width, height, format, type, pixels, destinationOffset = 0) {
        x |= 0; y |= 0; width |= 0; height |= 0; destinationOffset >>>= 0;
        if (format !== this.RGBA || type !== this.UNSIGNED_BYTE) {
            this.__setError(this.INVALID_ENUM); return;
        }
        if (x < 0 || y < 0 || width < 0 || height < 0 || x + width > this.canvas.width || y + height > this.canvas.height) {
            this.__setError(this.INVALID_VALUE); return;
        }
        if (!(pixels instanceof Uint8Array) && !(pixels instanceof Uint8ClampedArray)) throw new TypeError('readPixels destination must be Uint8Array or Uint8ClampedArray');
        const byteLength = width * height * 4;
        if (destinationOffset + byteLength > pixels.length) {
            this.__setError(this.INVALID_OPERATION); return;
        }
        if (byteLength === 0) return;
        const bytes = __rw_webgl_read_pixels(this.__handle, x, y, width, height);
        if (bytes.length !== byteLength) {
            this.__setError(this.INVALID_OPERATION); return;
        }
        pixels.set(bytes, destinationOffset);
    }
    flush() {}
    finish() {}
}

class __RWCanvasElement extends __RWElement {
    constructor(handle) {
        super(handle);
        Object.defineProperty(this, '__context', { value: null, writable: true, enumerable: false });
        Object.defineProperty(this, '__contextType', { value: '', writable: true, enumerable: false });
        const parseDimension = (value, fallback) => {
            const number = Number.parseInt(value == null ? '' : value, 10);
            return Number.isFinite(number) && number > 0 ? Math.min(number, 16384) : fallback;
        };
        this.__width = parseDimension(this.getAttribute('width'), 300);
        this.__height = parseDimension(this.getAttribute('height'), 150);
    }
    get width() { return this.__width; }
    set width(value) {
        const number = Number(value);
        if (!Number.isFinite(number) || number <= 0) return;
        this.__width = Math.min(Math.trunc(number), 16384);
        if (this.__context) __rw_canvas_resize(this.__handle, this.__width, this.__height);
    }
    get height() { return this.__height; }
    set height(value) {
        const number = Number(value);
        if (!Number.isFinite(number) || number <= 0) return;
        this.__height = Math.min(Math.trunc(number), 16384);
        if (this.__context) __rw_canvas_resize(this.__handle, this.__width, this.__height);
    }
    getContext(type) {
        type = String(type).toLowerCase();
        if (type === '2d') {
            if (this.__context && this.__contextType !== '2d') return null;
            if (!__rw_canvas_create(this.__handle, this.__width, this.__height)) return null;
            if (!this.__context) { this.__context = new __RWCanvasRenderingContext2D(this, this.__handle); this.__contextType = '2d'; }
            return this.__context;
        }
        if (type === 'webgl' || type === 'experimental-webgl' || type === 'webgl2') {
            const requested = type === 'webgl2' ? 'webgl2' : 'webgl';
            if (this.__context && (this.__contextType === '2d' || this.__contextType !== requested)) return null;
            if (!__rw_canvas_create(this.__handle, this.__width, this.__height)) return null;
            if (!this.__context) { this.__context = new __RWWebGLRenderingContext(this, this.__handle); this.__contextType = requested; }
            return this.__context;
        }
        return null;
    }
    toDataURL(type = 'image/png', quality = undefined) {
        const normalized = String(type).toLowerCase();
        if (!['image/png', 'image/jpeg', 'image/webp'].includes(normalized)) return 'data:,';
        const numericQuality = quality === undefined ? 0.92 : Number(quality);
        return __rw_canvas_export_data_url(this.__handle, normalized, Number.isFinite(numericQuality) ? numericQuality : 0.92);
    }
    toBlob(callback, type = 'image/png', quality = undefined) {
        if (typeof callback !== 'function') throw new TypeError('toBlob callback must be a function');
        const normalized = String(type).toLowerCase();
        if (!['image/png', 'image/jpeg', 'image/webp'].includes(normalized)) {
            queueMicrotask(() => callback(null));
            return;
        }
        const numericQuality = quality === undefined ? 0.92 : Number(quality);
        const bytes = new Uint8Array(__rw_canvas_export_bytes(this.__handle, normalized, Number.isFinite(numericQuality) ? numericQuality : 0.92));
        queueMicrotask(() => callback(new __RWBlob([bytes], { type: normalized })));
    }
}

function __rwCopyCanvasSurface(surface, width, height) {
    if (!surface.__context) surface.getContext('2d');
    const pixels = new Uint8ClampedArray(__rw_canvas_get_image_data(surface.__handle, 0, 0, width, height));
    const copy = document.createElement('canvas');
    copy.width = width; copy.height = height;
    copy.getContext('2d').putImageData(new __RWImageData(pixels, width, height), 0, 0);
    return copy;
}

class __RWImageBitmap {
    constructor(canvas, width = canvas.width, height = canvas.height) {
        Object.defineProperties(this, {
            __canvas: { value: canvas, enumerable: false },
            width: { value: width, enumerable: true },
            height: { value: height, enumerable: true },
            closed: { value: false, writable: true, enumerable: true },
        });
    }
    close() { this.closed = true; }
}

function __rwSnapshotSource(source, options = {}) {
    if (source instanceof __RWImageBitmap && source.closed) {
        const error = new Error('closed ImageBitmap cannot be used as a source'); error.name = 'InvalidStateError'; throw error;
    }
    let base, sourceWidth, sourceHeight;
    if (source instanceof __RWImageData) {
        base = document.createElement('canvas'); base.width = source.width; base.height = source.height;
        base.getContext('2d').putImageData(source, 0, 0);
        sourceWidth = source.width; sourceHeight = source.height;
    } else if (source instanceof __RWCanvasElement || source instanceof __RWOffscreenCanvas || source instanceof __RWImageBitmap) {
        const surface = source instanceof __RWImageBitmap ? source.__canvas : source.__canvas || source;
        sourceWidth = surface.width; sourceHeight = surface.height;
        base = __rwCopyCanvasSurface(surface, sourceWidth, sourceHeight);
    } else if (source instanceof __RWImageElement || source instanceof __RWImage) {
        if (!source.complete || source.__imageId < 0) {
            const error = new Error('image has not loaded successfully'); error.name = 'InvalidStateError'; throw error;
        }
        sourceWidth = source.naturalWidth; sourceHeight = source.naturalHeight;
        const bytes = new Uint8ClampedArray(__rw_decoded_image_rgba(source.__imageId));
        base = document.createElement('canvas'); base.width = sourceWidth; base.height = sourceHeight;
        base.getContext('2d').putImageData(new __RWImageData(bytes, sourceWidth, sourceHeight), 0, 0);
    } else {
        const error = new Error('createImageBitmap supports Canvas, OffscreenCanvas, ImageBitmap, ImageData and decoded Image'); error.name = 'TypeError'; throw error;
    }
    const sx = Math.trunc(Number(options.sx ?? 0)), sy = Math.trunc(Number(options.sy ?? 0));
    const sw = Math.trunc(Number(options.sw ?? sourceWidth)), sh = Math.trunc(Number(options.sh ?? sourceHeight));
    if (![sx, sy, sw, sh].every(Number.isFinite) || sx < 0 || sy < 0 || sw <= 0 || sh <= 0 || sx + sw > sourceWidth || sy + sh > sourceHeight) {
        const error = new Error('createImageBitmap crop rectangle is outside the source'); error.name = 'IndexSizeError'; throw error;
    }
    const resizeWidth = options.resizeWidth === undefined ? sw : Math.trunc(Number(options.resizeWidth));
    const resizeHeight = options.resizeHeight === undefined ? sh : Math.trunc(Number(options.resizeHeight));
    if (!Number.isFinite(resizeWidth) || !Number.isFinite(resizeHeight) || resizeWidth <= 0 || resizeHeight <= 0) {
        const error = new Error('createImageBitmap resize dimensions must be positive'); error.name = 'InvalidStateError'; throw error;
    }
    let result = base;
    if (sx !== 0 || sy !== 0 || sw !== sourceWidth || sh !== sourceHeight || resizeWidth !== sw || resizeHeight !== sh) {
        result = document.createElement('canvas'); result.width = resizeWidth; result.height = resizeHeight;
        const resultContext = result.getContext('2d');
        resultContext.imageSmoothingEnabled = options.resizeQuality !== 'pixelated';
        resultContext.drawImage(base, sx, sy, sw, sh, 0, 0, resizeWidth, resizeHeight);
    }
    return new __RWImageBitmap(result, resizeWidth, resizeHeight);
}

globalThis.createImageBitmap = function(source, options = {}) {
    return new Promise((resolve, reject) => queueMicrotask(() => {
        try { resolve(__rwSnapshotSource(source, options)); } catch (error) { reject(error); }
    }));
};

class __RWOffscreenCanvas {
    constructor(width, height) {
        if (arguments.length < 2) throw new TypeError('OffscreenCanvas requires width and height');
        this.__canvas = document.createElement('canvas');
        this.__canvas.width = Math.max(1, Math.trunc(Number(width)));
        this.__canvas.height = Math.max(1, Math.trunc(Number(height)));
        this.__contextType = '';
    }
    get width() { return this.__canvas.width; }
    set width(value) { this.__canvas.width = value; }
    get height() { return this.__canvas.height; }
    set height(value) { this.__canvas.height = value; }
    getContext(type, ...options) { const context = this.__canvas.getContext(type, ...options); if (context) this.__contextType = String(type).toLowerCase(); return context; }
    convertToBlob(options = {}) {
        return new Promise((resolve, reject) => this.__canvas.toBlob(blob => blob ? resolve(blob) : reject(new Error('OffscreenCanvas conversion failed')), options.type || 'image/png', options.quality));
    }
    transferToImageBitmap() {
        if (!this.__contextType) this.getContext('2d');
        const bitmap = new __RWImageBitmap(__rwCopyCanvasSurface(this.__canvas, this.width, this.height));
        __rw_canvas_clear_backing(this.__canvas.__handle);
        return bitmap;
    }
}

class __RWImageElement extends __RWElement {
    constructor(handle) {
        super(handle);
        this.__imageId = -1;
        this.__naturalWidth = 0;
        this.__naturalHeight = 0;
        this.__complete = false;
        this.onload = null;
        this.onerror = null;
        this.__currentSrc = __rw_element_current_src(handle);
        const info = __rw_element_image_info(handle);
        if (info && info.length === 3) {
            this.__imageId = info[0]; this.__naturalWidth = info[1]; this.__naturalHeight = info[2]; this.__complete = true;
        }
    }
    get src() { return this.getAttribute('src') || ''; }
    get currentSrc() { return this.__currentSrc || __rw_element_current_src(this.__handle) || ''; }
    get srcset() { return this.getAttribute('srcset') || ''; }
    set srcset(value) { this.setAttribute('srcset', String(value)); }
    set src(value) {
        value = String(value);
        this.setAttribute('src', value);
        this.__complete = false;
        const result = __rw_element_load_image(this.__handle, value);
        if (result && result[0] === 0) {
            this.__imageId = result[1]; this.__naturalWidth = result[2]; this.__naturalHeight = result[3];
            this.__currentSrc = value;
            this.__complete = true;
            queueMicrotask(() => this.dispatchEvent(new __RWEvent('load')));
        } else {
            this.__imageId = -1; this.__naturalWidth = 0; this.__naturalHeight = 0; this.__complete = true;
            queueMicrotask(() => this.dispatchEvent(new __RWEvent('error')));
        }
    }
    get naturalWidth() { const info = __rw_element_image_info(this.__handle); return info && info.length === 3 ? info[1] : this.__naturalWidth; }
    get naturalHeight() { const info = __rw_element_image_info(this.__handle); return info && info.length === 3 ? info[2] : this.__naturalHeight; }
    get complete() { const info = __rw_element_image_info(this.__handle); return info && info.length === 3 ? true : this.__complete; }
    get width() { const value = Number.parseInt(this.getAttribute('width') || '', 10); return Number.isFinite(value) && value >= 0 ? value : this.__naturalWidth; }
    set width(value) { this.setAttribute('width', String(Math.max(0, Math.trunc(Number(value) || 0)))); }
    get height() { const value = Number.parseInt(this.getAttribute('height') || '', 10); return Number.isFinite(value) && value >= 0 ? value : this.__naturalHeight; }
    set height(value) { this.setAttribute('height', String(Math.max(0, Math.trunc(Number(value) || 0)))); }
}

class __RWVideoElement extends __RWImageElement {
    constructor(handle) {
        super(handle);
        this.__currentTime = 0;
        this.__paused = true;
        this.onloadedmetadata = null;
        this.oncanplay = null;
    }
    get src() { return this.getAttribute('src') || ''; }
    set src(value) {
        value = String(value); this.setAttribute('src', value); this.__currentTime = 0;
        const result = __rw_element_load_video(this.__handle, value);
        if (result && result[0] === 0) {
            this.__imageId = result[1]; this.__naturalWidth = result[2]; this.__naturalHeight = result[3]; this.__complete = true;
            queueMicrotask(() => { this.dispatchEvent(new __RWEvent('loadedmetadata')); this.dispatchEvent(new __RWEvent('canplay')); this.dispatchEvent(new __RWEvent('load')); });
        } else {
            this.__imageId = -1; this.__naturalWidth = 0; this.__naturalHeight = 0; this.__complete = true;
            queueMicrotask(() => this.dispatchEvent(new __RWEvent('error')));
        }
    }
    get videoWidth() { return this.naturalWidth; }
    get videoHeight() { return this.naturalHeight; }
    get readyState() { const info = __rw_element_image_info(this.__handle); return info && info.length === 3 ? 4 : 0; }
    get currentTime() {
        const state = __rw_element_video_state(this.__handle);
        return state && state.length === 3 ? state[0] : this.__currentTime;
    }
    set currentTime(value) {
        value = Number(value);
        if (!Number.isFinite(value) || value < 0) throw new TypeError('video currentTime must be finite and non-negative');
        if (!__rw_element_set_video_time(this.__handle, value)) {
            const error = new Error('video layer is unavailable for seeking'); error.name = 'NotSupportedError'; throw error;
        }
        this.__currentTime = value;
    }
    get duration() {
        const state = __rw_element_video_state(this.__handle);
        return state && state.length === 3 ? state[1] : NaN;
    }
    get ended() {
        const state = __rw_element_video_state(this.__handle);
        return !!(state && state.length === 3 && state[2]);
    }
    get paused() { return this.__paused; }
    play() { this.__paused = false; return Promise.resolve(); }
    pause() { this.__paused = true; }
}

class __RWHTMLAudioElement extends __RWElement {
    constructor(handle) {
        super(handle);
        this.__paused = true;
        this.__sourceRevision = 0;
        this.__seekRevision = 0;
    }
    get src() { return this.getAttribute('src') || ''; }
    set src(value) {
        this.__sourceRevision += 1;
        this.removeAttribute('data-offset');
        this.setAttribute('data-rw-source-revision', String(this.__sourceRevision));
        this.setAttribute('src', String(value));
    }
    get volume() {
        const value = Number(this.getAttribute('data-volume') ?? '1');
        return Number.isFinite(value) ? Math.max(0, Math.min(1, value)) : 1;
    }
    set volume(value) {
        value = Number(value);
        if (!Number.isFinite(value) || value < 0 || value > 1) throw new RangeError('audio volume must be within 0..=1');
        this.setAttribute('data-volume', String(value));
    }
    get muted() { return this.hasAttribute('muted'); }
    set muted(value) { if (value) this.setAttribute('muted', ''); else this.removeAttribute('muted'); }
    get loop() { return this.hasAttribute('loop'); }
    set loop(value) { if (value) this.setAttribute('loop', ''); else this.removeAttribute('loop'); }
    get currentTime() {
        const value = Number(this.getAttribute('data-offset') ?? '0');
        return Number.isFinite(value) && value >= 0 ? value : 0;
    }
    set currentTime(value) {
        value = Number(value);
        if (!Number.isFinite(value) || value < 0) throw new TypeError('audio currentTime must be finite and non-negative');
        this.__seekRevision += 1;
        this.setAttribute('data-rw-seek-revision', String(this.__seekRevision));
        this.setAttribute('data-offset', String(value));
    }
    get paused() { return this.__paused; }
    play() { this.__paused = false; return Promise.resolve(); }
    pause() { this.__paused = true; }
    load() {}
}

class __RWAudioParam {
    constructor(context, nodeId, which) {
        this.context = context;
        this.__nodeId = nodeId;
        this.__which = which;
    }
    get value() { return __rw_webaudio_param_value(this.__nodeId, this.__which); }
    set value(value) {
        if (!__rw_webaudio_param_set(this.__nodeId, this.__which, Number(value))) throw new TypeError('invalid AudioParam value');
    }
    __schedule(kind, value, time, constant = 1) {
        if (!__rw_webaudio_param_schedule(this.__nodeId, this.__which, kind, Number(time), Number(value), Number(constant))) throw new RangeError('invalid AudioParam schedule');
        return this;
    }
    setValueAtTime(value, startTime) { return this.__schedule(0, value, startTime); }
    linearRampToValueAtTime(value, endTime) { return this.__schedule(1, value, endTime); }
    exponentialRampToValueAtTime(value, endTime) { return this.__schedule(2, value, endTime); }
    setTargetAtTime(target, startTime, timeConstant) { return this.__schedule(3, target, startTime, timeConstant); }
    cancelScheduledValues(startTime) {
        if (!__rw_webaudio_param_cancel(this.__nodeId, this.__which, Number(startTime))) throw new RangeError('invalid cancel time');
        return this;
    }
    cancelAndHoldAtTime(cancelTime) {
        if (!__rw_webaudio_param_hold(this.__nodeId, this.__which, Number(cancelTime))) throw new RangeError('invalid cancel time');
        return this;
    }
}

class __RWAudioNode {
    constructor(context, nodeId) {
        this.context = context;
        this.__nodeId = nodeId;
    }
    get channelCount() { return __rw_webaudio_channel_count(this.__nodeId); }
    set channelCount(value) {
        value = Number(value);
        if (!Number.isInteger(value) || value < 1 || value > 6) throw new TypeError('channelCount must be an integer within 1..6');
        if (!__rw_webaudio_channel_count_set(this.__nodeId, value)) {
            const error = new Error('channelCount is constrained for this AudioNode'); error.name = 'InvalidStateError'; throw error;
        }
    }
    get channelCountMode() { return __rw_webaudio_channel_count_mode(this.__nodeId); }
    set channelCountMode(value) {
        value = String(value);
        if (value !== 'max' && value !== 'clamped-max' && value !== 'explicit') throw new TypeError('unsupported channelCountMode');
        if (!__rw_webaudio_channel_count_mode_set(this.__nodeId, value)) {
            const error = new Error('channelCountMode is constrained for this AudioNode'); error.name = 'InvalidStateError'; throw error;
        }
    }
    get channelInterpretation() { return __rw_webaudio_channel_interpretation(this.__nodeId); }
    set channelInterpretation(value) {
        value = String(value);
        if (value !== 'speakers' && value !== 'discrete') throw new TypeError('unsupported channelInterpretation');
        if (!__rw_webaudio_channel_interpretation_set(this.__nodeId, value)) {
            const error = new Error('channelInterpretation is constrained for this AudioNode'); error.name = 'InvalidStateError'; throw error;
        }
    }
    connect(destination, output = 0, input = 0) {
        output = Number(output); input = Number(input);
        if (!Number.isInteger(output) || output < 0 || !Number.isInteger(input) || input < 0) throw new RangeError('Web Audio port index is invalid');
        if (destination instanceof __RWAudioParam) {
            if (!__rw_webaudio_connect_param(this.__nodeId, destination.__nodeId, output, destination.__which)) throw new TypeError('cannot connect Web Audio node to AudioParam');
            return;
        }
        if (!destination || typeof destination.__nodeId !== 'number' || !__rw_webaudio_connect(this.__nodeId, destination.__nodeId, output, input)) throw new TypeError('cannot connect Web Audio nodes');
        return destination;
    }
    disconnect(destination, output, input) {
        if (destination instanceof __RWAudioParam) {
            const outputIndex = output === undefined ? -1 : Number(output);
            if (!Number.isInteger(outputIndex) || outputIndex < -1) throw new RangeError('Web Audio output port is invalid');
            if (!__rw_webaudio_disconnect_param(this.__nodeId, destination.__nodeId, destination.__which, outputIndex)) throw new TypeError('cannot disconnect Web Audio AudioParam');
            return;
        }
        let id = -1, outputIndex = -1, inputIndex = -1;
        if (typeof destination === 'number') {
            outputIndex = Number(destination);
        } else if (destination !== undefined) {
            if (!destination || typeof destination.__nodeId !== 'number') throw new TypeError('disconnect destination is invalid');
            id = destination.__nodeId;
            if (output !== undefined) outputIndex = Number(output);
            if (input !== undefined) inputIndex = Number(input);
        } else if (output !== undefined || input !== undefined) {
            throw new TypeError('disconnect port requires a node or output index');
        }
        if (!Number.isInteger(outputIndex) || outputIndex < -1 || !Number.isInteger(inputIndex) || inputIndex < -1) throw new RangeError('Web Audio port index is invalid');
        if (!__rw_webaudio_disconnect(this.__nodeId, id, outputIndex, inputIndex)) throw new TypeError('cannot disconnect Web Audio node');
    }
}

class __RWAudioDestinationNode extends __RWAudioNode {}

class __RWOscillatorNode extends __RWAudioNode {
    constructor(context, nodeId) {
        super(context, nodeId);
        this.__type = 'sine';
        this.frequency = new __RWAudioParam(context, nodeId, 1);
        this.onended = null;
    }
    get type() { return this.__type; }
    set type(value) {
        value = String(value);
        if (!__rw_webaudio_set_wave(this.__nodeId, value)) throw new TypeError('unsupported oscillator type');
        this.__type = value;
    }
    start(when = this.context.currentTime) {
        if (!__rw_webaudio_start(this.__nodeId, Number(when))) throw new Error('oscillator start time is invalid or already started');
    }
    stop(when = this.context.currentTime) {
        if (!__rw_webaudio_stop(this.__nodeId, Number(when))) throw new Error('oscillator stop time is invalid');
    }
}

class __RWConstantSourceNode extends __RWAudioNode {
    constructor(context, nodeId) {
        super(context, nodeId);
        this.offset = new __RWAudioParam(context, nodeId, 2);
        this.onended = null;
    }
    start(when = this.context.currentTime) {
        if (!__rw_webaudio_start(this.__nodeId, Number(when))) throw new Error('constant source start time is invalid or already started');
    }
    stop(when = this.context.currentTime) {
        if (!__rw_webaudio_stop(this.__nodeId, Number(when))) throw new Error('constant source stop time is invalid');
    }
}

class __RWGainNode extends __RWAudioNode {
    constructor(context, nodeId) {
        super(context, nodeId);
        this.gain = new __RWAudioParam(context, nodeId, 0);
    }
}

class __RWAudioBuffer {
    constructor(contextOrOptions, channels, length, sampleRate) {
        if (contextOrOptions && typeof contextOrOptions === 'object' && 'length' in contextOrOptions && typeof contextOrOptions.createGain !== 'function') {
            const options = contextOrOptions;
            contextOrOptions = null;
            channels = options.numberOfChannels === undefined ? 1 : options.numberOfChannels;
            length = options.length;
            sampleRate = options.sampleRate;
        }
        channels = Number(channels);
        length = Number(length);
        sampleRate = Number(sampleRate);
        if (!Number.isInteger(channels) || channels < 1 || channels > 6) throw new RangeError('AudioBuffer supports one through six channels');
        if (!Number.isInteger(length) || length < 1) throw new RangeError('AudioBuffer length must be positive');
        if (!Number.isFinite(sampleRate) || sampleRate < 1000 || sampleRate > 384000) throw new RangeError('AudioBuffer sampleRate is unsupported');
        this.context = contextOrOptions;
        this.numberOfChannels = channels;
        this.length = length;
        this.sampleRate = sampleRate;
        this.duration = length / sampleRate;
        this.__channels = Array.from({ length: channels }, () => new Float32Array(length));
    }
    getChannelData(channel) {
        const index = Number(channel);
        const data = this.__channels[index];
        if (!data) throw new RangeError('AudioBuffer channel is out of range');
        return data;
    }
    copyFromChannel(destination, channelNumber, bufferOffset = 0) {
        const source = this.getChannelData(channelNumber);
        const offset = Math.max(0, Math.trunc(Number(bufferOffset) || 0));
        const count = Math.min(destination.length, source.length - offset);
        for (let index = 0; index < count; index++) destination[index] = source[offset + index];
    }
    copyToChannel(source, channelNumber, bufferOffset = 0) {
        const destination = this.getChannelData(channelNumber);
        const offset = Math.max(0, Math.trunc(Number(bufferOffset) || 0));
        const count = Math.min(source.length, destination.length - offset);
        for (let index = 0; index < count; index++) destination[offset + index] = source[index];
    }
}

class __RWAudioBufferSourceNode extends __RWAudioNode {
    constructor(context, nodeId) {
        super(context, nodeId);
        this.buffer = null;
        this.loop = false;
        this.loopStart = 0;
        this.loopEnd = 0;
        this.playbackRate = new __RWAudioParam(context, nodeId, 5);
        this.onended = null;
    }
    start(when = this.context.currentTime, offset = 0, duration) {
        const buffer = this.buffer;
        if (!(buffer instanceof __RWAudioBuffer)) throw new TypeError('AudioBufferSourceNode requires an AudioBuffer');
        when = Number(when);
        offset = Number(offset);
        if (!__rw_webaudio_buffer_configure(this.__nodeId, buffer.numberOfChannels, buffer.length, buffer.sampleRate)) throw new Error('AudioBuffer configuration is invalid');
        for (let channel = 0; channel < buffer.numberOfChannels; channel++) {
            if (!__rw_webaudio_buffer_channel(this.__nodeId, channel, Array.from(buffer.getChannelData(channel)))) throw new Error('AudioBuffer channel upload failed');
        }
        const durationValue = arguments.length >= 3 ? Number(duration) : -1;
        if (!__rw_webaudio_start_buffer(this.__nodeId, when, offset, durationValue, !!this.loop, Number(this.loopStart), Number(this.loopEnd))) throw new Error('AudioBufferSourceNode start is invalid or already called');
    }
    stop(when = this.context.currentTime) {
        if (!__rw_webaudio_stop(this.__nodeId, Number(when))) throw new Error('AudioBufferSourceNode stop is invalid');
    }
}

class __RWDelayNode extends __RWAudioNode {
    constructor(context, nodeId, maxDelayTime) {
        super(context, nodeId);
        this.delayTime = new __RWAudioParam(context, nodeId, 0);
        this.__maxDelayTime = maxDelayTime;
    }
}

class __RWStereoPannerNode extends __RWAudioNode {
    constructor(context, nodeId) {
        super(context, nodeId);
        this.pan = new __RWAudioParam(context, nodeId, 6);
    }
}

class __RWChannelSplitterNode extends __RWAudioNode {
    constructor(context, nodeId, numberOfOutputs) {
        super(context, nodeId);
        this.numberOfInputs = 1;
        this.numberOfOutputs = numberOfOutputs;
    }
}

class __RWChannelMergerNode extends __RWAudioNode {
    constructor(context, nodeId, numberOfInputs) {
        super(context, nodeId);
        this.numberOfInputs = numberOfInputs;
        this.numberOfOutputs = 1;
    }
}

class __RWDynamicsCompressorNode extends __RWAudioNode {
    constructor(context, nodeId) {
        super(context, nodeId);
        this.threshold = new __RWAudioParam(context, nodeId, 7);
        this.knee = new __RWAudioParam(context, nodeId, 8);
        this.ratio = new __RWAudioParam(context, nodeId, 9);
        this.attack = new __RWAudioParam(context, nodeId, 10);
        this.release = new __RWAudioParam(context, nodeId, 11);
    }
    get reduction() { return __rw_webaudio_reduction(this.__nodeId); }
}

class __RWConvolverNode extends __RWAudioNode {
    constructor(context, nodeId) {
        super(context, nodeId);
        this.__buffer = null;
        this.__normalize = true;
    }
    get buffer() { return this.__buffer; }
    set buffer(value) {
        if (value === null) {
            if (!__rw_webaudio_convolver_clear(this.__nodeId)) throw new Error('cannot clear ConvolverNode buffer');
            this.__buffer = null;
            return;
        }
        if (!(value instanceof __RWAudioBuffer)) throw new TypeError('ConvolverNode buffer requires an AudioBuffer or null');
        if (![1, 2, 4].includes(value.numberOfChannels) || value.sampleRate !== this.context.sampleRate) {
            const error = new Error('ConvolverNode supports one, two or four impulse channels at the context sample rate'); error.name = 'NotSupportedError'; throw error;
        }
        if (!__rw_webaudio_convolver_configure(this.__nodeId, value.numberOfChannels, value.length, value.sampleRate, this.__normalize)) throw new Error('ConvolverNode buffer configuration failed');
        for (let channel = 0; channel < value.numberOfChannels; channel++) {
            if (!__rw_webaudio_convolver_channel(this.__nodeId, channel, Array.from(value.getChannelData(channel)))) throw new Error('ConvolverNode impulse upload failed');
        }
        this.__buffer = value;
    }
    get normalize() { return this.__normalize; }
    set normalize(value) { this.__normalize = !!value; }
}

class __RWWaveShaperNode extends __RWAudioNode {
    constructor(context, nodeId) {
        super(context, nodeId);
        this.__curve = null;
        this.__curveSet = false;
        this.__oversample = 'none';
    }
    get curve() { return this.__curve === null ? null : new Float32Array(this.__curve); }
    set curve(value) {
        if (value === null) {
            if (!__rw_webaudio_waveshaper_curve(this.__nodeId, [])) throw new Error('cannot clear WaveShaper curve');
            this.__curve = null;
            return;
        }
        if (!(value instanceof Float32Array)) throw new TypeError('WaveShaper curve requires a Float32Array or null');
        if (this.__curveSet) { const error = new Error('WaveShaper curve can only be set once'); error.name = 'InvalidStateError'; throw error; }
        if (value.length < 2) { const error = new Error('WaveShaper curve requires at least two values'); error.name = 'InvalidStateError'; throw error; }
        const values = Array.from(value);
        if (values.some(sample => !Number.isFinite(sample))) throw new TypeError('WaveShaper curve values must be finite');
        if (!__rw_webaudio_waveshaper_curve(this.__nodeId, values)) throw new Error('WaveShaper curve upload failed');
        this.__curve = new Float32Array(values);
        this.__curveSet = true;
    }
    get oversample() { return this.__oversample; }
    set oversample(value) {
        value = String(value);
        if (value !== 'none' && value !== '2x' && value !== '4x') throw new TypeError('unsupported WaveShaper oversample mode');
        if (!__rw_webaudio_waveshaper_oversample(this.__nodeId, value)) throw new Error('WaveShaper oversample update failed');
        this.__oversample = value;
    }
}

class __RWBiquadFilterNode extends __RWAudioNode {
    constructor(context, nodeId) {
        super(context, nodeId);
        this.__type = 'lowpass';
        this.frequency = new __RWAudioParam(context, nodeId, 1);
        this.Q = new __RWAudioParam(context, nodeId, 3);
        this.detune = new __RWAudioParam(context, nodeId, 4);
    }
    get type() { return this.__type; }
    set type(value) {
        value = String(value);
        if (!__rw_webaudio_set_biquad_type(this.__nodeId, value)) throw new TypeError('unsupported BiquadFilter type');
        this.__type = value;
    }
}

class __RWMediaElementAudioSourceNode extends __RWAudioNode {
    constructor(context, nodeId, element) {
        super(context, nodeId);
        this.mediaElement = element;
    }
}

class __RWAudioContext {
    constructor() {
        if (!__rw_webaudio_create_context()) throw new Error('only one AudioContext is supported per document');
        this.destination = new __RWAudioDestinationNode(this, 0);
        this.state = 'running';
        this.sampleRate = 48000;
    }
    get currentTime() { return __rw_webaudio_current_time(); }
    createOscillator() {
        const id = __rw_webaudio_create_node(0);
        if (id < 0) throw new Error('cannot create OscillatorNode');
        return new __RWOscillatorNode(this, id);
    }
    createGain() {
        const id = __rw_webaudio_create_node(1);
        if (id < 0) throw new Error('cannot create GainNode');
        return new __RWGainNode(this, id);
    }
    createConstantSource() {
        const id = __rw_webaudio_create_node(2);
        if (id < 0) throw new Error('cannot create ConstantSourceNode');
        return new __RWConstantSourceNode(this, id);
    }
    createBuffer(numberOfChannels, length, sampleRate) {
        return new __RWAudioBuffer(this, numberOfChannels, length, sampleRate);
    }
    createBufferSource() {
        const id = __rw_webaudio_create_node(3);
        if (id < 0) throw new Error('cannot create AudioBufferSourceNode');
        return new __RWAudioBufferSourceNode(this, id);
    }
    createDelay(maxDelayTime = 1) {
        maxDelayTime = Number(maxDelayTime);
        const id = __rw_webaudio_create_delay(maxDelayTime);
        if (id < 0) throw new RangeError('unsupported DelayNode maxDelayTime');
        return new __RWDelayNode(this, id, maxDelayTime);
    }
    createStereoPanner() {
        const id = __rw_webaudio_create_node(4);
        if (id < 0) throw new Error('cannot create StereoPannerNode');
        return new __RWStereoPannerNode(this, id);
    }
    createDynamicsCompressor() {
        const id = __rw_webaudio_create_node(6);
        if (id < 0) throw new Error('cannot create DynamicsCompressorNode');
        return new __RWDynamicsCompressorNode(this, id);
    }
    createConvolver() {
        const id = __rw_webaudio_create_node(7);
        if (id < 0) throw new Error('cannot create ConvolverNode');
        return new __RWConvolverNode(this, id);
    }
    createWaveShaper() {
        const id = __rw_webaudio_create_node(8);
        if (id < 0) throw new Error('cannot create WaveShaperNode');
        return new __RWWaveShaperNode(this, id);
    }
    createChannelSplitter(numberOfOutputs = 6) {
        numberOfOutputs = Number(numberOfOutputs);
        if (!Number.isInteger(numberOfOutputs) || numberOfOutputs < 1 || numberOfOutputs > 6) throw new RangeError('ChannelSplitterNode supports 1..6 outputs');
        const id = __rw_webaudio_create_channel_splitter(numberOfOutputs);
        if (id < 0) throw new Error('cannot create ChannelSplitterNode');
        return new __RWChannelSplitterNode(this, id, numberOfOutputs);
    }
    createChannelMerger(numberOfInputs = 6) {
        numberOfInputs = Number(numberOfInputs);
        if (!Number.isInteger(numberOfInputs) || numberOfInputs < 1 || numberOfInputs > 6) throw new RangeError('ChannelMergerNode supports 1..6 inputs');
        const id = __rw_webaudio_create_channel_merger(numberOfInputs);
        if (id < 0) throw new Error('cannot create ChannelMergerNode');
        return new __RWChannelMergerNode(this, id, numberOfInputs);
    }
    createBiquadFilter() {
        const id = __rw_webaudio_create_node(5);
        if (id < 0) throw new Error('cannot create BiquadFilterNode');
        return new __RWBiquadFilterNode(this, id);
    }
    createMediaElementSource(element) {
        if (!element || typeof element.__handle !== 'number' || !(element instanceof __RWHTMLAudioElement || element instanceof __RWVideoElement)) throw new TypeError('createMediaElementSource requires an HTMLAudioElement or HTMLVideoElement');
        if (element.hasAttribute('data-rw-webaudio-node')) throw new Error('media element already has an audio graph source');
        const id = __rw_webaudio_create_media_source(element.__handle);
        if (id < 0) throw new Error('cannot create MediaElementAudioSourceNode');
        element.setAttribute('data-rw-webaudio-node', String(id));
        return new __RWMediaElementAudioSourceNode(this, id, element);
    }
    resume() { this.state = 'running'; return Promise.resolve(); }
    suspend() { this.state = 'suspended'; return Promise.resolve(); }
    close() { this.state = 'closed'; return Promise.resolve(); }
}

class __RWFontFace {
    constructor(family, source, descriptors = {}) {
        this.family = String(family).trim().replace(/^['"]|['"]$/g, '');
        this.source = String(source);
        this.weight = String(descriptors.weight ?? '400');
        this.style = String(descriptors.style ?? 'normal');
        this.unicodeRange = String(descriptors.unicodeRange ?? 'U+0-10FFFF');
        this.display = String(descriptors.display ?? 'auto');
        this.status = 'unloaded';
        this.error = null;
        this.__promise = null;
    }
    get loaded() { return this.__promise || this.load(); }
    load() {
        if (this.status === 'loaded') return Promise.resolve(this);
        if (this.__promise) return this.__promise;
        this.status = 'loading';
        this.__promise = new Promise((resolve, reject) => queueMicrotask(() => {
            if (__rw_fontface_load(this.family, this.source, this.weight, this.style)) {
                this.status = 'loaded';
                this.__injectStyle();
                resolve(this);
            } else {
                this.status = 'error';
                this.error = new Error('FontFace source could not be loaded');
                reject(this.error);
            }
        }));
        return this.__promise;
    }
    __injectStyle() {
        if (this.__style || !globalThis.document || !document.head) return;
        const style = document.createElement('style');
        style.setAttribute('data-rw-fontface', this.family);
        style.textContent = "@font-face{font-family:'" + this.family.replaceAll("'", "\\'") + "';src:" + this.source + ";font-weight:" + this.weight + ";font-style:" + this.style + ";}";
        document.head.appendChild(style);
        this.__style = style;
        this.__css = style.textContent;
    }
}

class __RWFontFaceSet {
    constructor() { this.__faces = []; this.status = 'loaded'; this.ready = Promise.resolve(this); }
    get size() { return this.__faces.length; }
    add(face) {
        if (!(face instanceof __RWFontFace)) throw new TypeError('FontFaceSet.add expects a FontFace');
        if (!this.__faces.includes(face)) this.__faces.push(face);
        return this;
    }
    delete(face) {
        const index = this.__faces.indexOf(face);
        if (index < 0) return false;
        this.__faces.splice(index, 1);
        return true;
    }
    has(face) { return this.__faces.includes(face); }
    clear() { this.__faces.length = 0; }
    __matches(font) {
        const text = String(font).toLowerCase();
        return this.__faces.filter(face => text.includes(face.family.toLowerCase()));
    }
    load(font, _text = 'BESbswy') {
        return Promise.all(this.__matches(font).map(face => face.load())).then(() => this.__matches(font));
    }
    check(font, _text = 'BESbswy') {
        return this.__matches(font).some(face => face.status === 'loaded');
    }
    entries() { return this.__faces.map(face => [face.family, face])[Symbol.iterator](); }
    keys() { return this.entries(); }
    values() { return this.__faces[Symbol.iterator](); }
    forEach(callback, thisArg) { for (const face of this.__faces) callback.call(thisArg, face, face.family, this); }
    [Symbol.iterator]() { return this.values(); }
}

const __rw_font_face_set = new __RWFontFaceSet();

const __rw_node_cache = new Map();
function __rw_node(handle) {
    if (typeof handle !== 'number' || handle < 0) return null;
    const type = __rw_node_type(handle);
    if (type === 0) return null;
    if (type === 9) return globalThis.document || null;
    let node = __rw_node_cache.get(handle);
    if (!node) {
        const tag = type === 1 ? (__rw_tag_name(handle) || '').toLowerCase() : '';
        const svgGeometry = tag === 'path' || tag === 'rect' || tag === 'circle' || tag === 'ellipse' || tag === 'line' || tag === 'polyline' || tag === 'polygon';
        node = type === 1 ? (svgGeometry ? new __RWSVGGeometryElement(handle) : tag === 'canvas' ? new __RWCanvasElement(handle) : tag === 'img' ? new __RWImageElement(handle) : tag === 'video' ? new __RWVideoElement(handle) : tag === 'audio' ? new __RWHTMLAudioElement(handle) : new __RWElement(handle)) : new __RWNode(handle, type);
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
globalThis.addEventListener = (type, listener, options) => __rw_add_listener(__rw_window_listeners, String(type), listener, options);
globalThis.removeEventListener = (type, listener, options) => __rw_remove_listener(__rw_window_listeners, String(type), listener, options);
globalThis.dispatchEvent = event => __rw_dispatch_event(globalThis, __rw_window_listeners, event);
globalThis.Event = __RWEvent;
globalThis.CustomEvent = __RWCustomEvent;
globalThis.AbortSignal = __RWAbortSignal;
globalThis.AbortController = __RWAbortController;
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
    readyState: 'loading',
    visibilityState: 'visible',
    hidden: false,
    fonts: __rw_font_face_set,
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
    addEventListener(type, listener, options) { __rw_add_listener(__rw_document_listeners, String(type), listener, options); },
    removeEventListener(type, listener, options) { __rw_remove_listener(__rw_document_listeners, String(type), listener, options); },
    dispatchEvent(event) { return __rw_dispatch_event(globalThis.document, __rw_document_listeners, event); },
};

const __rw_html_handle = __rw_query_selector('html');
document.documentElement = __rw_html_handle < 0 ? null : __rw_node(__rw_html_handle);
document.__handle = __rw_html_handle < 0 ? -1 : __rw_parent(__rw_html_handle);
document.head = document.querySelector('head');
document.body = document.querySelector('body');
document.scripts = document.querySelectorAll('script');
document.images = document.querySelectorAll('img');
globalThis.HTMLCanvasElement = __RWCanvasElement;
globalThis.SVGGeometryElement = __RWSVGGeometryElement;
globalThis.HTMLCanvasRenderingContext2D = __RWCanvasRenderingContext2D;
globalThis.CanvasRenderingContext2D = __RWCanvasRenderingContext2D;
globalThis.ImageData = __RWImageData;
globalThis.CanvasGradient = __RWCanvasGradient;
globalThis.CanvasPattern = __RWCanvasPattern;
globalThis.Blob = __RWBlob;
globalThis.DOMMatrixReadOnly = __RWDOMMatrixReadOnly;
globalThis.DOMMatrix = __RWDOMMatrix;
globalThis.DOMPointReadOnly = __RWDOMPointReadOnly;
globalThis.DOMPoint = __RWDOMPoint;
globalThis.Path2D = __RWPath2D;
globalThis.OffscreenCanvas = __RWOffscreenCanvas;
globalThis.ImageBitmap = __RWImageBitmap;
globalThis.Image = __RWImage;
globalThis.HTMLImageElement = __RWImageElement;
globalThis.HTMLVideoElement = __RWVideoElement;
globalThis.HTMLAudioElement = __RWHTMLAudioElement;
globalThis.Audio = function(src) {
    const element = document.createElement('audio');
    if (arguments.length) element.src = String(src);
    return element;
};
globalThis.AudioParam = __RWAudioParam;
globalThis.AudioNode = __RWAudioNode;
globalThis.AudioDestinationNode = __RWAudioDestinationNode;
globalThis.OscillatorNode = __RWOscillatorNode;
globalThis.GainNode = __RWGainNode;
globalThis.ConstantSourceNode = __RWConstantSourceNode;
globalThis.AudioBuffer = __RWAudioBuffer;
globalThis.AudioBufferSourceNode = __RWAudioBufferSourceNode;
globalThis.DelayNode = __RWDelayNode;
globalThis.StereoPannerNode = __RWStereoPannerNode;
globalThis.ChannelSplitterNode = __RWChannelSplitterNode;
globalThis.ChannelMergerNode = __RWChannelMergerNode;
globalThis.DynamicsCompressorNode = __RWDynamicsCompressorNode;
globalThis.ConvolverNode = __RWConvolverNode;
globalThis.WaveShaperNode = __RWWaveShaperNode;
globalThis.BiquadFilterNode = __RWBiquadFilterNode;
globalThis.MediaElementAudioSourceNode = __RWMediaElementAudioSourceNode;
globalThis.AudioContext = __RWAudioContext;
globalThis.webkitAudioContext = __RWAudioContext;
globalThis.FontFace = __RWFontFace;
globalThis.FontFaceSet = __RWFontFaceSet;
globalThis.WebGLRenderingContext = __RWWebGLRenderingContext;
globalThis.WebGL2RenderingContext = __RWWebGLRenderingContext;
globalThis.WebGLBuffer = __RWWebGLBuffer;
globalThis.WebGLTexture = __RWWebGLTexture;
globalThis.WebGLFramebuffer = __RWWebGLFramebuffer;
globalThis.WebGLRenderbuffer = __RWWebGLRenderbuffer;
globalThis.WebGLVertexArrayObject = __RWWebGLVertexArrayObject;

