// AltairCAM 公式サイト スクリプト

(() => {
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

  // GitHub Releases から累計ダウンロード数を取得して表示
  const totalDownloadsEl = document.querySelector("[data-total-downloads]");
  const totalDownloadsSepEl = document.querySelector("[data-total-downloads-sep]");
  if (totalDownloadsEl) {
    const cacheKey = "altaircam_total_downloads_v1";
    const cacheTtlMs = 30 * 60 * 1000;

    const renderTotalDownloads = (total) => {
      if (!Number.isFinite(total) || total <= 0) return;
      totalDownloadsEl.textContent = isEnglish
        ? `${total.toLocaleString("en-US")} downloads`
        : `累計 ${total.toLocaleString("ja-JP")} DL`;
      totalDownloadsEl.hidden = false;
      if (totalDownloadsSepEl) {
        totalDownloadsSepEl.hidden = false;
      }
    };

    const readCachedTotal = () => {
      try {
        const raw = window.sessionStorage.getItem(cacheKey);
        if (!raw) return null;
        const parsed = JSON.parse(raw);
        if (parsed && Number.isFinite(parsed.total) && Date.now() - parsed.ts < cacheTtlMs) {
          return parsed.total;
        }
      } catch {
        return null;
      }
      return null;
    };

    const saveCachedTotal = (total) => {
      try {
        window.sessionStorage.setItem(cacheKey, JSON.stringify({ total, ts: Date.now() }));
      } catch {
        // ストレージが利用できない環境では保存しない
      }
    };

    const cachedTotal = readCachedTotal();
    if (cachedTotal !== null) {
      renderTotalDownloads(cachedTotal);
    } else {
      (async () => {
        let url = "https://api.github.com/repos/Altairu/AltairCAM/releases?per_page=100";
        let total = 0;
        let pages = 0;

        try {
          while (url && pages < 5) {
            const response = await fetch(url, {
              priority: "low",
              headers: { Accept: "application/vnd.github+json" },
            });
            if (!response.ok) return;

            const releases = await response.json();
            if (!Array.isArray(releases)) return;

            for (const release of releases) {
              if (!release || !Array.isArray(release.assets)) continue;
              for (const asset of release.assets) {
                if (asset && typeof asset.download_count === "number") {
                  total += asset.download_count;
                }
              }
            }

            const linkHeader = response.headers.get("Link") || "";
            const nextMatch = linkHeader.match(/<([^>]+)>;\s*rel="next"/);
            url = nextMatch ? nextMatch[1] : "";
            pages += 1;
          }

          if (total > 0) {
            saveCachedTotal(total);
            renderTotalDownloads(total);
          }
        } catch {
          // 取得に失敗した場合は非表示のままにする
        }
      })();
    }
  }

})();
