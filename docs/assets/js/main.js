// AltairCAM 公式サイト スクリプト

(() => {
  const THEME_STORAGE_KEY = "color-scheme";

  const colorSchemeMeta = document.querySelector('meta[name="color-scheme"]');
  const darkMedia = window.matchMedia("(prefers-color-scheme: dark)");

  // 現在の描画テーマを取得する
  function getRenderedScheme() {
    try {
      const saved = localStorage.getItem(THEME_STORAGE_KEY);
      if (saved === "light" || saved === "dark") {
        return saved;
      }
    } catch {
      // localStorage が使えない環境では OS 設定にフォールバックする
    }
    return darkMedia.matches ? "dark" : "light";
  }

  // meta 要素にカラースキームを反映する
  function applySchemeMeta(value) {
    if (colorSchemeMeta) {
      colorSchemeMeta.content = value === "light" || value === "dark" ? value : "light dark";
    }
  }

  // 2状態テーマ切替ボタンの初期化
  document.querySelectorAll("[data-theme-toggle]").forEach((button) => {
    button.addEventListener("click", () => {
      const current = getRenderedScheme();
      const target = current === "dark" ? "light" : "dark";
      const system = darkMedia.matches ? "dark" : "light";

      try {
        if (target === system) {
          // OS 設定と一致したら保存値を削除して追従状態に戻す
          localStorage.removeItem(THEME_STORAGE_KEY);
          applySchemeMeta("light dark");
        } else {
          localStorage.setItem(THEME_STORAGE_KEY, target);
          applySchemeMeta(target);
        }
      } catch {
        applySchemeMeta(target === system ? "light dark" : target);
      }
    });
  });

  // 別タブでのテーマ変更を同期する
  window.addEventListener("storage", (event) => {
    if (event.key === THEME_STORAGE_KEY) {
      applySchemeMeta(event.newValue ?? "light dark");
    }
  });

  // モバイルナビゲーション開閉
  const menuToggle = document.querySelector("[data-menu-toggle]");
  const mobileMenu = document.getElementById("mobile-menu");
  if (menuToggle && mobileMenu) {
    menuToggle.addEventListener("click", () => {
      const isOpen = mobileMenu.classList.toggle("is-open");
      menuToggle.setAttribute("aria-expanded", String(isOpen));
    });
    mobileMenu.querySelectorAll("a").forEach((link) => {
      link.addEventListener("click", () => {
        mobileMenu.classList.remove("is-open");
        menuToggle.setAttribute("aria-expanded", "false");
      });
    });
  }

  // 埋め込み動画の動作設定と右クリックメニュー抑止
  const prefersReducedMotion = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  const isEnglish = document.documentElement.lang.toLowerCase().startsWith("en");

  document.querySelectorAll(".window-video-wrap").forEach((wrap) => {
    wrap.addEventListener("contextmenu", (event) => {
      event.preventDefault();
    });
  });

  if (prefersReducedMotion) {
    document.querySelectorAll(".window-video-wrap video").forEach((video) => {
      video.pause();
    });
  }

  // デモショーケースのタブ切替
  const tablist = document.querySelector('[role="tablist"]');
  if (tablist) {
    const tabs = Array.from(tablist.querySelectorAll('[role="tab"]'));
    const panels = tabs.map((tab) => document.getElementById(tab.getAttribute("aria-controls")));

    function activateTab(index, shouldFocus = false) {
      tabs.forEach((tab, i) => {
        const selected = i === index;
        tab.setAttribute("aria-selected", String(selected));
        tab.tabIndex = selected ? 0 : -1;
        const panel = panels[i];
        if (panel) {
          panel.hidden = !selected;
          const video = panel.querySelector("video");
          if (video) {
            if (selected) {
              if (!prefersReducedMotion) {
                video.currentTime = 0;
                video.play().catch(() => {});
              }
            } else {
              video.pause();
            }
          }
        }
      });
      if (shouldFocus) {
        tabs[index].focus();
      }
    }

    tabs.forEach((tab, index) => {
      tab.addEventListener("click", () => activateTab(index, false));
      tab.addEventListener("keydown", (event) => {
        let nextIndex = null;
        if (event.key === "ArrowDown" || event.key === "ArrowRight") {
          nextIndex = (index + 1) % tabs.length;
        } else if (event.key === "ArrowUp" || event.key === "ArrowLeft") {
          nextIndex = (index - 1 + tabs.length) % tabs.length;
        } else if (event.key === "Home") {
          nextIndex = 0;
        } else if (event.key === "End") {
          nextIndex = tabs.length - 1;
        }
        if (nextIndex !== null) {
          event.preventDefault();
          activateTab(nextIndex, true);
        }
      });
    });
  }

  // コードブロックのコピーボタン
  document.querySelectorAll("[data-copy-target]").forEach((button) => {
    const originalText = button.textContent;
    button.addEventListener("click", async () => {
      const targetId = button.getAttribute("data-copy-target");
      const codeEl = targetId ? document.getElementById(targetId) : null;
      if (!codeEl) return;

      try {
        await navigator.clipboard.writeText(codeEl.textContent.trim());
        button.textContent = isEnglish ? "Copied" : "コピー済み";
      } catch {
        button.textContent = isEnglish ? "Failed" : "失敗";
      }

      window.setTimeout(() => {
        button.textContent = originalText;
      }, 1800);
    });
  });

})();
