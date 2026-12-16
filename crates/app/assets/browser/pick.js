// One-shot element picker for a Browser tab (design mode). The GUI runs this
// function with JSON-quoted arguments: (key, styleProps, htmlCap). It adds a
// hover outline and capture-phase listeners. The first click picks the
// element; Esc cancels. Both remove everything. The result stays in a
// window property named `key` until the GUI reads it with its poll script.
// Nothing here can call the app.
function (key, props, cap) {
  if (Object.getOwnPropertyDescriptor(window, key)) return;
  var state = { done: false, out: "" };
  var box = document.createElement("div");
  box.style.cssText =
    "position:fixed;pointer-events:none;z-index:2147483647;display:none;" +
    "box-sizing:border-box;border:2px solid #3b82f6;" +
    "background:rgba(59,130,246,0.12);margin:0;padding:0";
  var root = document.documentElement;
  if (root) root.appendChild(box);
  var swallow = ["mousedown", "mouseup", "pointerdown", "pointerup", "auxclick", "contextmenu"];

  function block(e) {
    e.preventDefault();
    e.stopPropagation();
    e.stopImmediatePropagation();
  }
  function move(e) {
    var t = e.target;
    if (!(t instanceof Element) || t === box) return;
    var r = t.getBoundingClientRect();
    box.style.display = "block";
    box.style.left = r.left + "px";
    box.style.top = r.top + "px";
    box.style.width = r.width + "px";
    box.style.height = r.height + "px";
  }
  function cleanup() {
    document.removeEventListener("mousemove", move, true);
    document.removeEventListener("click", click, true);
    document.removeEventListener("keydown", keydown, true);
    window.removeEventListener("pagehide", cancel, true);
    swallow.forEach(function (name) {
      document.removeEventListener(name, block, true);
    });
    if (box.parentNode) box.parentNode.removeChild(box);
  }
  function finish(out) {
    if (state.done) return;
    state.done = true;
    state.out = out;
    cleanup();
  }
  function cancel() {
    finish(JSON.stringify({ cancelled: true }));
  }
  function keydown(e) {
    if (e.key === "Escape") {
      block(e);
      cancel();
    }
  }
  function click(e) {
    block(e);
    var t = e.target;
    if (!(t instanceof Element)) return cancel();
    var out;
    try {
      out = JSON.stringify(describe(t));
    } catch (err) {
      out = JSON.stringify({ cancelled: true });
    }
    finish(out);
  }

  function chain(el) {
    var out = [];
    var n = el;
    while (n && n.nodeType === 1 && out.length < 32) {
      var tag = n.localName;
      var nth = 1;
      for (var s = n.previousElementSibling; s; s = s.previousElementSibling) {
        if (s.localName === tag) nth++;
      }
      var id = n.getAttribute("id") || "";
      var unique = false;
      if (id) {
        try {
          unique = document.querySelectorAll("#" + CSS.escape(id)).length === 1;
        } catch (err) {}
      }
      var data = [];
      if (out.length === 0) {
        for (var i = 0; i < n.attributes.length && data.length < 8; i++) {
          var a = n.attributes[i];
          if (a.name.indexOf("data-") !== 0 || !a.value || a.value.length > 200) continue;
          var count = 0;
          try {
            var same = document.querySelectorAll(tag + "[" + CSS.escape(a.name) + "]");
            for (var j = 0; j < same.length; j++) {
              if (same[j].getAttribute(a.name) === a.value) count++;
            }
          } catch (err) {}
          data.push([a.name, a.value, count === 1]);
        }
      }
      out.push({ tag: tag, id: id, id_unique: unique, nth: nth, data: data });
      if (unique) break;
      n = n.parentElement;
    }
    return out;
  }

  // outerHTML without values: no value attributes, no password inputs,
  // no textarea text.
  function html(el) {
    var tag = el.localName;
    if (tag === "input" && (el.getAttribute("type") || "").toLowerCase() === "password") {
      return '<input type="password"><!-- value removed -->';
    }
    var copy = el.cloneNode(true);
    var all = [copy].concat(Array.prototype.slice.call(copy.querySelectorAll("*")));
    all.forEach(function (x) {
      if (x.localName === "input" && (x.getAttribute("type") || "").toLowerCase() === "password") {
        x.replaceWith(document.createComment(" password input removed "));
        return;
      }
      x.removeAttribute("value");
      if (x.localName === "textarea") x.textContent = "";
    });
    return copy.outerHTML.slice(0, cap);
  }

  function describe(el) {
    var computed = window.getComputedStyle(el);
    var styles = [];
    props.forEach(function (p) {
      var v = computed.getPropertyValue(p);
      if (v) styles.push([p, v]);
    });
    var r = el.getBoundingClientRect();
    return {
      tag: el.localName,
      chain: chain(el),
      html: html(el),
      styles: styles,
      rect: [Math.round(r.left), Math.round(r.top), Math.round(r.width), Math.round(r.height)],
    };
  }

  state.cancel = cancel;
  Object.defineProperty(window, key, { value: state, configurable: true });
  document.addEventListener("mousemove", move, true);
  document.addEventListener("click", click, true);
  document.addEventListener("keydown", keydown, true);
  window.addEventListener("pagehide", cancel, true);
  swallow.forEach(function (name) {
    document.addEventListener(name, block, true);
  });
}
