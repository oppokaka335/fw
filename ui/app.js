/* fw panel — vanilla JS, без CDN */
(function () {
  "use strict";

  // Вкладки
  document.querySelectorAll(".tab").forEach(function (btn) {
    btn.addEventListener("click", function () {
      document.querySelectorAll(".tab").forEach(function (b) { b.classList.remove("active"); });
      document.querySelectorAll(".tabpage").forEach(function (p) { p.classList.remove("active"); });
      btn.classList.add("active");
      var page = document.getElementById("tab-" + btn.dataset.tab);
      if (page) page.classList.add("active");
    });
  });

  // Источники
  var esc = function (s) {
    return String(s == null ? "" : s).replace(/[&<>"]/g, function (c) {
      return { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" }[c];
    });
  };

  function loadSources() {
    fetch("/admin/sources", { credentials: "same-origin" })
      .then(function (r) { return r.ok ? r.json() : []; })
      .catch(function () { return []; })
      .then(function (rows) {
        if (!Array.isArray(rows)) return;
        var tb = document.getElementById("sources-tbody");
        if (!tb) return;
        if (!rows.length) {
          tb.innerHTML = '<tr><td colspan="7" class="empty">пока нет запусков</td></tr>';
          return;
        }
        tb.innerHTML = rows.map(function (s) {
          var pause = s.pause_until > 0 ? "да" : "нет";
          return "<tr>"
            + "<td>" + esc(s.id) + "</td>"
            + "<td>" + esc(s.state) + "</td>"
            + "<td>" + esc(s.raw_found) + "</td>"
            + "<td>" + esc(s.valid_found) + "</td>"
            + "<td>" + esc(s.captcha_count) + "</td>"
            + "<td>" + pause + "</td>"
            + '<td><button class="toggle" data-id="' + esc(s.id) + '">'
            + (s.enabled ? "вкл" : "выкл") + "</button></td>"
            + "</tr>";
        }).join("");
      });
  }

  document.addEventListener("click", function (ev) {
    var btn = ev.target.closest("button.toggle");
    if (!btn) return;
    fetch("/admin/source/" + encodeURIComponent(btn.dataset.id) + "/toggle", {
      method: "POST", credentials: "same-origin"
    }).then(loadSources);
  });

  // Опрос статуса раз в 2 с
  function token() {
    var m = window.location.search.match(/token=([^&]+)/);
    return m ? decodeURIComponent(m[1]) : "";
  }
  function setStatus(d) {
    if (!d) return;
    var mode = document.getElementById("mode");
    if (mode) mode.textContent = d.mode || "STOPPED";
    var map = {
      "c-alive": d.alive, "c-rich": d.rich, "c-free": d.free,
      "c-empty": d.empty, "c-gb": d.gb_day, "c-captcha": d.captchas_hour
    };
    Object.keys(map).forEach(function (id) {
      var el = document.getElementById(id);
      if (el) el.textContent = map[id] != null ? String(map[id]) : "0";
    });
  }

  function poll() {
    fetch("/admin/status", { credentials: "same-origin" })
      .then(function (r) { return r.ok ? r.json() : null; })
      .then(function (d) {
        setStatus(d);
        if (btnStop && d) btnStop.disabled = !d.running;
      })
      .catch(function () {});
  }

  // Кандидаты (status=pending, только маски)
  function loadCandidates() {
    fetch("/admin/candidates", { credentials: "same-origin" })
      .then(function (r) { return r.ok ? r.json() : []; })
      .catch(function () { return []; })
      .then(function (rows) {
        if (!Array.isArray(rows)) return;
        var tb = document.getElementById("cand-tbody");
        if (!tb) return;
        if (!rows.length) {
          tb.innerHTML = '<tr><td colspan="4" class="empty">кандидатов нет</td></tr>';
          return;
        }
        tb.innerHTML = rows.map(function (c) {
          var link = c.source_url
            ? '<a href="' + esc(c.source_url) + '" target="_blank" rel="noopener">' + esc(c.source_url.slice(0, 60)) + "…</a>"
            : "-";
          var when = c.found_at ? new Date(c.found_at).toISOString().slice(0, 16).replace("T", " ") : "";
          return "<tr><td>" + esc(c.provider) + "</td><td>" + esc(c.mask)
            + "</td><td>" + link + "</td><td>" + esc(when) + "</td></tr>";
        }).join("");
      });
  }

  // Ключи: тир/статус после пробы + причина отказа текстом
  function loadKeys() {
    fetch("/admin/keys", { credentials: "same-origin" })
      .then(function (r) { return r.ok ? r.json() : []; })
      .catch(function () { return []; })
      .then(function (rows) {
        if (!Array.isArray(rows)) return;
        var tb = document.getElementById("keys-tbody");
        if (!tb) return;
        if (!rows.length) {
          tb.innerHTML = '<tr><td colspan="7" class="empty">ключей нет</td></tr>';
          return;
        }
        tb.innerHTML = rows.map(function (k) {
          var link = k.source_url
            ? '<a href="' + esc(k.source_url) + '" target="_blank" rel="noopener">' + esc(k.source_url.slice(0, 40)) + "…</a>"
            : "-";
          var when = k.found_at ? new Date(k.found_at).toISOString().slice(0, 16).replace("T", " ") : "";
          var err = k.last_error ? esc(String(k.last_error).slice(0, 140)) : "";
          return "<tr><td>" + esc(k.provider) + "</td><td>" + esc(k.mask)
            + "</td><td>" + esc(k.tier) + "</td><td>" + esc(k.status)
            + "</td><td>" + link + "</td><td>" + esc(when)
            + '</td><td class="err">' + err + "</td></tr>";
        }).join("");
      });
  }

  // Управление циклом
  var btnStart = document.getElementById("btn-start");
  var btnStop = document.getElementById("btn-stop");
  function post(url) {
    return fetch(url, { method: "POST", credentials: "same-origin" })
      .then(function (r) { return r.json().catch(function () { return {}; }); })
      .catch(function () { return {}; });
  }
  if (btnStart) {
    btnStart.addEventListener("click", function () { post("/admin/start"); });
  }
  if (btnStop) {
    btnStop.addEventListener("click", function () { post("/admin/stop"); });
  }
  var btnCycle = document.getElementById("btn-cycle");
  if (btnCycle) {
    btnCycle.addEventListener("click", function () {
      post("/admin/cycle").then(function (res) {
        if (res && res.running) alert("Цикл уже работает — дождитесь завершения.");
      });
    });
  }
  var btnReport = document.getElementById("btn-report");
  if (btnReport) {
    btnReport.addEventListener("click", function () {
      post("/admin/report").then(function () {
        window.open("/admin/report/latest?token=" + encodeURIComponent(token()), "_blank");
      });
    });
  }

  // Лог: хвост журнала раз в 3 с
  function loadJournal() {
    fetch("/admin/journal?tail=200", { credentials: "same-origin" })
      .then(function (r) { return r.ok ? r.text() : ""; })
      .catch(function () { return ""; })
      .then(function (text) {
        var el = document.getElementById("log");
        if (el) el.textContent = text || "(журнал пуст)";
      });
  }

  poll();
  setInterval(poll, 2000);
  loadSources();
  setInterval(loadSources, 2000);
  loadCandidates();
  setInterval(loadCandidates, 4000);
  loadKeys();
  setInterval(loadKeys, 4000);
  loadJournal();
  setInterval(loadJournal, 3000);
})();
