// Design-reference only. Draws the engraved linework of the Security Thread
// world into empty SVGs, once, on load:
//   <svg class="mt-rosette" data-rosette viewBox="-100 -100 200 200">  header rosette
//   <svg class="mt-band" data-band viewBox="0 0 390 22">              wave band
//   <svg class="mt-seal" data-seal="G" viewBox="-100 -100 200 200">   ring + letter
//   <svg class="mt-pin" data-pin viewBox="-100 -100 200 200">          cap pin
// The apps draw the same curves natively (Compose Canvas, SwiftUI Path).
(function () {
  "use strict";
  var SVG_NS = "http://www.w3.org/2000/svg";

  function el(tag, attrs) {
    var node = document.createElementNS(SVG_NS, tag);
    Object.keys(attrs).forEach(function (key) { node.setAttribute(key, attrs[key]); });
    return node;
  }

  /** Hypotrochoid: a circle of radius r rolling inside one of radius R, pen at d. */
  function rosettePath(R, r, d, turns, steps) {
    var path = "";
    for (var i = 0; i <= steps; i++) {
      var t = (i / steps) * Math.PI * 2 * turns;
      var x = (R - r) * Math.cos(t) + d * Math.cos(((R - r) / r) * t);
      var y = (R - r) * Math.sin(t) - d * Math.sin(((R - r) / r) * t);
      path += (i ? "L" : "M") + x.toFixed(2) + " " + y.toFixed(2);
    }
    return path;
  }

  var ROSETTE_LAYERS = [[60, 21, 38, 7], [72, 27, 30, 9], [48, 15, 34, 5]];
  var RING = [96, 8, 14, 8, 600];

  function drawRosette(svg) {
    ROSETTE_LAYERS.forEach(function (spec, index) {
      svg.appendChild(el("path", { d: rosettePath(spec[0], spec[1], spec[2], spec[3], 900), opacity: String(1 - index * 0.2) }));
    });
  }

  function drawBand(svg) {
    var width = 390;
    for (var line = 0; line < 6; line++) {
      var path = "";
      for (var x = 0; x <= width; x += 3) {
        var y = 11 + Math.sin(x / 9 + line * 0.9) * (5 + line * 0.6) * Math.cos(x / 61);
        path += (x ? "L" : "M") + x + " " + y.toFixed(2);
      }
      svg.appendChild(el("path", { d: path }));
    }
  }

  function drawSeal(svg, letter, withDisc) {
    if (withDisc) svg.appendChild(el("circle", { r: 98 }));
    svg.appendChild(el("path", { d: rosettePath.apply(null, RING) }));
    if (letter) {
      var text = el("text", { x: 0, y: 6, "text-anchor": "middle", "dominant-baseline": "central" });
      text.textContent = letter;
      svg.appendChild(text);
    }
  }

  function draw() {
    document.querySelectorAll("svg[data-rosette]").forEach(drawRosette);
    document.querySelectorAll("svg[data-band]").forEach(drawBand);
    document.querySelectorAll("svg[data-seal]").forEach(function (svg) { drawSeal(svg, svg.dataset.seal, false); });
    document.querySelectorAll("svg[data-pin]").forEach(function (svg) { drawSeal(svg, "", true); });
  }

  window.mtGuilloche = { rosettePath: rosettePath, ring: RING };
  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", draw);
  else draw();
})();
