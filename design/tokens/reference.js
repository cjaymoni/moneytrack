// Design-reference only: the interactions the HTML screens demonstrate.
// Each block runs only when its elements are on the page. Money is held in
// integer pesewas, as in the core. Load after guilloche.js.
(function () {
  "use strict";
  var MINUS = "−";
  var SVG_NS = "http://www.w3.org/2000/svg";
  var reducedMotion = window.matchMedia("(prefers-reduced-motion: reduce)").matches;

  /** Integer pesewas to "1,234.50" with a true minus sign. */
  function formatPesewas(pesewas) {
    var sign = pesewas < 0 ? MINUS : "";
    var abs = Math.abs(pesewas);
    return sign + Math.floor(abs / 100).toLocaleString("en-GH") + "." + String(abs % 100).padStart(2, "0");
  }
  function svg(tag, attrs) {
    var node = document.createElementNS(SVG_NS, tag);
    Object.keys(attrs).forEach(function (k) { node.setAttribute(k, attrs[k]); });
    return node;
  }
  /** Put a figure in an element, setting a leading minus in the UI face. */
  function setFigure(target, formatted) {
    target.replaceChildren();
    if (formatted.charAt(0) === MINUS) {
      var sign = document.createElement("span");
      sign.className = "sign";
      sign.textContent = MINUS;
      target.append(sign, formatted.slice(1));
    } else {
      target.textContent = formatted;
    }
  }

  /* ---- single-choice groups: seals, direction ---- */
  document.querySelectorAll("[data-choice]").forEach(function (group) {
    var choices = group.querySelectorAll("button");
    choices.forEach(function (choice) {
      choice.addEventListener("click", function () {
        choices.forEach(function (other) { other.setAttribute("aria-pressed", String(other === choice)); });
      });
    });
  });

  /* ---- switches ---- */
  document.querySelectorAll('[role="switch"]').forEach(function (control) {
    control.addEventListener("click", function () {
      control.setAttribute("aria-checked", String(control.getAttribute("aria-checked") !== "true"));
      control.dispatchEvent(new CustomEvent("mt-change", { bubbles: true }));
    });
  });

  /* ---- the thread: confirm a waiting row in place ---- */
  var waitTitle = document.querySelector("[data-wait-title]");
  function refreshWaiting() {
    var waiting = document.querySelectorAll("[data-wait]:not(.is-threaded)").length;
    if (waitTitle) waitTitle.textContent = waiting === 0 ? "All alerts checked" : waiting === 1 ? "1 alert waiting for you" : waiting + " alerts waiting for you";
    document.querySelectorAll("[data-count]").forEach(function (badge) { badge.dataset.count = String(waiting); });
  }
  document.querySelectorAll("[data-thread]").forEach(function (button) {
    button.addEventListener("click", function () {
      var row = button.closest("[data-wait]");
      var finish = function () { row.classList.remove("is-threading"); row.classList.add("is-threaded"); refreshWaiting(); };
      row.classList.add("is-threading");
      if (reducedMotion) { finish(); return; }
      row.addEventListener("animationend", function onEnd(event) {
        if (event.target !== row) return;
        row.removeEventListener("animationend", onEnd);
        finish();
      });
    });
  });

  /* ---- checking one alert ---- */
  var checkNote = document.querySelector("[data-checknote]");
  var confirmNote = document.querySelector("[data-confirm-note]");
  if (checkNote && confirmNote) {
    confirmNote.addEventListener("click", function () {
      checkNote.classList.add("is-threaded");
      checkNote.querySelector(".proof-line").textContent = "Checked 10 Nov, 09:41 · in the ledger";
      confirmNote.disabled = true;
      confirmNote.lastChild.textContent = "In the ledger";
    });
  }

  /* ---- keypad ---- */
  var amountEl = document.querySelector("[data-amount]");
  var saveEl = document.querySelector("[data-save]");
  if (amountEl && saveEl) {
    var MAX_DIGITS = 7;
    var typed = amountEl.textContent.trim() || "0";
    var toPesewas = function (text) {
      var parts = text.split(".");
      return parseInt(parts[0] || "0", 10) * 100 + parseInt((parts[1] || "").padEnd(2, "0").slice(0, 2), 10);
    };
    var render = function () {
      var parts = typed.split(".");
      var grouped = parseInt(parts[0] || "0", 10).toLocaleString("en-GH");
      amountEl.textContent = parts.length > 1 ? grouped + "." + parts[1] : grouped;
      var pesewas = toPesewas(typed);
      saveEl.disabled = pesewas === 0;
      saveEl.textContent = pesewas === 0 ? "Type an amount" : "Save GH₵" + formatPesewas(pesewas) + " out";
    };
    document.querySelectorAll("[data-key]").forEach(function (key) {
      key.addEventListener("click", function () {
        var value = key.dataset.key;
        if (value === "del") typed = typed.length > 1 ? typed.slice(0, -1) : "0";
        else if (value === ".") { if (typed.indexOf(".") === -1) typed += "."; }
        else {
          var fraction = typed.split(".")[1];
          if (fraction !== undefined && fraction.length >= 2) return;
          if (typed.replace(".", "").length >= MAX_DIGITS) return;
          typed = typed === "0" ? value : typed + value;
        }
        render();
      });
    });
    render();
  }

  /* ---- outlook: the engraved walk with what-ifs ---- */
  var chart = document.querySelector("[data-walk]");
  if (chart && window.mtGuilloche) {
    var START_DAY = 10, DAYS = 30, MONTH_DAYS = 30;
    var START_BALANCE = 241860, DAILY_SPEND = 6140, DAILY_SAVING = 2000;
    var RENT = 140000, DSTV = 16000, SALARY = 420000;
    var RENT_DAY = 25, RENT_LATE_DAY = 29, DSTV_DAY = 26, SALARY_DAY = 28;
    var W = 350, TOP = 10, BOTTOM = 150, FLOOR_SHARE = 0.16;
    var whatIf = { rent: false, dstv: false, daily: false };
    var lowBox = document.querySelector("[data-low]");
    var lowFig = document.querySelector("[data-low-fig]");
    var lowText = document.querySelector("[data-low-text]");
    var uid = "w" + Math.random().toString(36).slice(2, 7);

    var dayLabel = function (offset) { var d = START_DAY + offset; return d <= MONTH_DAYS ? d + " Nov" : (d - MONTH_DAYS) + " Dec"; };
    var project = function () {
      var rentDay = whatIf.rent ? RENT_LATE_DAY : RENT_DAY;
      var daily = DAILY_SPEND - (whatIf.daily ? DAILY_SAVING : 0);
      var balance = START_BALANCE, out = [START_BALANCE];
      for (var offset = 1; offset <= DAYS; offset++) {
        var day = START_DAY + offset;
        balance -= daily;
        if (day === rentDay) balance -= RENT;
        if (day === DSTV_DAY && !whatIf.dstv) balance -= DSTV;
        if (day === SALARY_DAY) balance += SALARY;
        out.push(balance);
      }
      return out;
    };
    // One scale above and below zero; zero always leaves a band for below.
    var draw = function (balances) {
      var max = Math.max.apply(null, balances.concat([1]));
      var min = Math.min(Math.min.apply(null, balances), -max * FLOOR_SHARE);
      var k = (BOTTOM - TOP) / (max - min);
      var y = function (v) { return TOP + (max - v) * k; };
      var x = function (i) { return (i / DAYS) * W; };
      var zeroY = y(0);
      chart.replaceChildren();
      var defs = svg("defs", {});
      var up = svg("pattern", { id: uid + "u", width: 4, height: 4, patternUnits: "userSpaceOnUse", patternTransform: "rotate(-25)" });
      up.appendChild(svg("line", { x1: 0, y1: 0, x2: 0, y2: 4, stroke: "var(--mt-note)", "stroke-width": 1 }));
      var down = svg("pattern", { id: uid + "d", width: 4, height: 4, patternUnits: "userSpaceOnUse", patternTransform: "rotate(30)" });
      down.appendChild(svg("line", { x1: 0, y1: 0, x2: 0, y2: 4, stroke: "var(--mt-vermilion)", "stroke-width": 1.2 }));
      down.appendChild(svg("line", { x1: 0, y1: 2, x2: 4, y2: 2, stroke: "var(--mt-vermilion)", "stroke-width": 0.8 }));
      var above = svg("clipPath", { id: uid + "a" }); above.appendChild(svg("rect", { x: -10, y: -20, width: W + 20, height: zeroY + 20 }));
      var below = svg("clipPath", { id: uid + "b" }); below.appendChild(svg("rect", { x: -10, y: zeroY, width: W + 20, height: 200 }));
      [up, down, above, below].forEach(function (n) { defs.appendChild(n); });
      chart.appendChild(defs);
      var line = "";
      balances.forEach(function (v, i) { line += (i ? "L" : "M") + x(i).toFixed(1) + " " + y(v).toFixed(1); });
      var area = line + "L" + W + " " + zeroY.toFixed(1) + "L0 " + zeroY.toFixed(1) + "Z";
      chart.appendChild(svg("path", { d: area, fill: "url(#" + uid + "u)", opacity: 0.55, "clip-path": "url(#" + uid + "a)" }));
      chart.appendChild(svg("path", { d: area, fill: "url(#" + uid + "d)", "clip-path": "url(#" + uid + "b)" }));
      chart.appendChild(svg("line", { x1: 0, y1: zeroY, x2: W, y2: zeroY, stroke: "var(--mt-ink)", "stroke-width": 1 }));
      chart.appendChild(svg("line", { x1: 0, y1: zeroY + 3, x2: W, y2: zeroY + 3, stroke: "var(--mt-ink)", "stroke-width": 0.5 }));
      chart.appendChild(svg("path", { d: line, fill: "none", stroke: "var(--mt-ink)", "stroke-width": 2.2, "stroke-linejoin": "round", "clip-path": "url(#" + uid + "a)" }));
      chart.appendChild(svg("path", { d: line, fill: "none", stroke: "var(--mt-vermilion)", "stroke-width": 2.6, "stroke-linejoin": "round", "clip-path": "url(#" + uid + "b)" }));
      var low = 0;
      balances.forEach(function (v, i) { if (v < balances[low]) low = i; });
      var lx = x(low), ly = y(balances[low]);
      chart.appendChild(svg("line", { x1: lx, y1: ly + 8, x2: lx, y2: BOTTOM + 10, stroke: "var(--mt-ink-2)", "stroke-width": 1, "stroke-dasharray": "2 3" }));
      var seal = svg("g", { transform: "translate(" + lx.toFixed(1) + " " + ly.toFixed(1) + ") scale(.075)" });
      seal.appendChild(svg("circle", { r: 100, fill: "var(--mt-paper)" }));
      seal.appendChild(svg("path", { d: window.mtGuilloche.rosettePath(80, 29, 46, 29, 500), fill: "none", stroke: balances[low] < 0 ? "var(--mt-vermilion)" : "var(--mt-ink)", "stroke-width": 9 }));
      chart.appendChild(seal);
      [["Today", 0, "start", false], [dayLabel(low), lx, "middle", true], ["10 Dec", W, "end", false]].forEach(function (l) {
        var t = svg("text", { x: l[1], y: BOTTOM + 24, "text-anchor": l[2] });
        t.textContent = l[0];
        if (l[3]) t.setAttribute("style", "fill:var(--mt-ink)");
        chart.appendChild(t);
      });
      var zero = svg("text", { x: W, y: zeroY - 7, "text-anchor": "end" });
      zero.textContent = "zero";
      chart.appendChild(zero);
      return low;
    };
    var renderOutlook = function () {
      var balances = project();
      var low = draw(balances);
      var value = balances[low];
      setFigure(lowFig, formatPesewas(value));
      lowBox.classList.toggle("is-under", value < 0);
      var gap = SALARY_DAY - (START_DAY + low);
      var when = gap === 1 ? ", the day before salary" : gap > 1 ? ", " + gap + " days before salary" : "";
      lowText.innerHTML = (value < 0 ? "You go below zero. " : "You stay above zero. ") + "Lowest on <b>" + dayLabel(low) + "</b>" + when + ".";
    };
    document.querySelectorAll("[data-whatif]").forEach(function (control) {
      control.addEventListener("mt-change", function () { whatIf[control.dataset.whatif] = control.getAttribute("aria-checked") === "true"; renderOutlook(); });
    });
    renderOutlook();
  }
})();
