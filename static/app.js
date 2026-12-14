(function () {
  'use strict';

  const params = new URLSearchParams(location.search);
  const DEFAULT_PATH = params.get('path') || '.';
  const treeEl = document.getElementById('tree');
  const diffEl = document.getElementById('diff');
  const docEl = document.getElementById('doc');
  const searchEl = document.getElementById('tree-search');
  const treePathEl = document.getElementById('tree-path');
  const gitOnlyEl = document.getElementById('git-only');

  let currentPath = DEFAULT_PATH;
  let selectedFile = null;
  let searchTimer = null;
  let gitOnly = params.get('git') !== '0';
  gitOnlyEl.checked = gitOnly;
  gitOnlyEl.title = '在 git 仓库内显示全部';
  const repoRoots = new Set();

  if (params.has('focus')) document.body.classList.add('focus');
  mermaid.initialize({
    startOnLoad: false,
    securityLevel: 'strict',
    theme: 'neutral',
    fontFamily: 'system-ui, -apple-system, "Segoe UI", "Noto Sans CJK SC", sans-serif'
  });

  async function api(endpoint, query) {
    const qs = new URLSearchParams();
    Object.keys(query).forEach(function (key) {
      if (query[key] !== null && query[key] !== undefined) qs.set(key, String(query[key]));
    });
    const response = await fetch(endpoint + '?' + qs);
    const data = await response.json();
    if (!response.ok) throw new Error(data.error || response.statusText);
    return data;
  }

  function notice(container, text) {
    const div = document.createElement('div');
    div.className = 'notice';
    div.textContent = text;
    container.appendChild(div);
  }

  function showError(title, message) {
    docEl.replaceChildren();
    notice(docEl, title + ': ' + message);
  }

  function row(title, text, badge) {
    const el = document.createElement('div');
    el.className = 'row';
    if (badge !== undefined && badge !== '') {
      const b = document.createElement('span');
      b.className = 'badge';
      b.textContent = badge;
      el.appendChild(b);
    }
    const name = document.createElement('span');
    name.className = 'name';
    name.textContent = text;
    el.appendChild(name);
    el.title = title || text;
    return el;
  }

  function markSelected(container, el) {
    container.querySelectorAll('.row.selected').forEach(function (node) {
      node.classList.remove('selected');
    });
    el.classList.add('selected');
  }

  function encodePath(path) {
    return path.split('/').map(encodeURIComponent).join('/');
  }

  function setUrl(dir, file) {
    const parts = [];
    if (params.has('focus')) parts.push('focus=1');
    parts.push('path=' + encodePath(dir));
    if (file) parts.push('file=' + encodePath(file));
    if (!gitOnly) parts.push('git=0');
    history.replaceState(null, '', location.pathname + '?' + parts.join('&'));
  }

  function formatBytes(size) {
    return size < 1024 ? size + ' B' : (size / 1024).toFixed(1) + ' KB';
  }

  function inRepo(path) {
    return Array.from(repoRoots).some(function (root) {
      return path === root || path.startsWith(root + '/');
    });
  }

  async function selectDir(dir) {
    const clean = dir.replace(/\/$/, '');
    currentPath = clean;
    selectedFile = null;
    treePathEl.textContent = clean;
    treePathEl.title = clean;
    document.getElementById('current').textContent = clean;
    searchEl.value = '';
    setUrl(clean, null);
    await loadDiff(clean);
    loadTree(clean);
  }

  function renderEntries(entries, container) {
    entries.forEach(function (entry) {
      const item = row(entry.path, entry.name, entry.is_repo ? 'repo' : '');
      item.addEventListener('click', function () {
        if (entry.is_dir) {
          selectDir(entry.path);
        } else {
          markSelected(treeEl, item);
          selectedFile = entry.path;
          showFile(entry.path);
        }
      });
      container.appendChild(item);
    });
  }

  async function loadTree(dir) {
    try {
      const data = await api('/api/tree', { path: dir });
      treeEl.replaceChildren();
      if (data.parent) {
        const up = row(data.parent, '..', '');
        up.addEventListener('click', function () { selectDir(data.parent); });
        treeEl.appendChild(up);
      }
      const filtered = gitOnly && !inRepo(dir);
      const entries = filtered
        ? data.entries.filter(function (entry) { return entry.is_dir && entry.is_repo; })
        : data.entries;
      renderEntries(entries, treeEl);
      if (filtered && !entries.length && data.entries.length) {
        notice(treeEl, '当前目录没有 git 仓库，取消“仅 git”查看全部');
      }
      if (data.truncated) notice(treeEl, '仅显示前 5000 项');
      if (!data.entries.length) notice(treeEl, '空目录');
    } catch (err) {
      treeEl.replaceChildren();
      notice(treeEl, '目录加载失败: ' + err.message);
    }
  }

  async function runSearch() {
    const query = searchEl.value.trim();
    if (!query) { loadTree(currentPath); return; }
    try {
      const data = await api('/api/search', { path: currentPath, q: query, limit: 200 });
      treeEl.replaceChildren();
      data.results.forEach(function (result) {
        const item = row(result.path, result.name, result.is_dir ? 'dir' : '');
        item.addEventListener('click', function () {
          if (result.is_dir) {
            selectDir(result.path);
          } else {
            markSelected(treeEl, item);
            selectedFile = result.path;
            showFile(result.path);
          }
        });
        treeEl.appendChild(item);
      });
      if (!data.results.length) {
        notice(treeEl, data.truncated ? '扫描已达上限，请进入更小的目录再搜索' : '无匹配');
      } else if (data.truncated) {
        notice(treeEl, '结果已截断');
      }
    } catch (err) {
      treeEl.replaceChildren();
      notice(treeEl, '搜索失败: ' + err.message);
    }
  }

  searchEl.addEventListener('input', function () {
    clearTimeout(searchTimer);
    searchTimer = setTimeout(runSearch, 250);
  });

  gitOnlyEl.addEventListener('change', function () {
    gitOnly = gitOnlyEl.checked;
    searchEl.value = '';
    setUrl(currentPath, selectedFile);
    loadTree(currentPath);
  });

  async function loadDiff(dir) {
    diffEl.replaceChildren();
    try {
      const data = await api('/api/diff', { path: dir });
      if (data.repo) repoRoots.add(data.repo);
      document.getElementById('diff-repo').textContent = data.repo ? data.repo.split('/').pop() : '';
      if (data.kind !== 'dir') return true;
      data.entries.forEach(function (entry) {
        const parts = entry.path.replace(/\/$/, '').split('/');
        const item = row(entry.path, parts[parts.length - 1], entry.status);
        item.addEventListener('click', function () { showDiffFile(entry.path); });
        diffEl.appendChild(item);
      });
      if (!data.entries.length) notice(diffEl, '工作区干净');
      if (data.truncated) notice(diffEl, '列表已截断');
      return true;
    } catch (err) {
      document.getElementById('diff-repo').textContent = '';
      notice(diffEl, '无 git 变更');
      return false;
    }
  }

  function patchView(text) {
    const pre = document.createElement('pre');
    if (text.length > 1024 * 1024 || text.split('\n').length > 5000) {
      pre.textContent = text;
      return pre;
    }
    text.split('\n').forEach(function (line) {
      const span = document.createElement('span');
      if (line.startsWith('+++') || line.startsWith('---')) span.className = 'hunk';
      else if (line.startsWith('+')) span.className = 'add';
      else if (line.startsWith('-')) span.className = 'del';
      else if (line.startsWith('@@')) span.className = 'hunk';
      else span.className = 'meta';
      span.textContent = line + '\n';
      pre.appendChild(span);
    });
    return pre;
  }

  async function showDiffFile(path) {
    try {
      const data = await api('/api/diff', { path: path });
      // porcelain 把未跟踪目录折叠成一条记录，目录没有 patch，改为进入该目录。
      if (data.kind === 'dir') {
        selectDir(path);
        return;
      }
      selectedFile = path;
      setUrl(currentPath, path);
      if (data.untracked) { await showFile(path); return; }
      docEl.replaceChildren();
      notice(docEl, path);
      [['已暂存', data.staged_patch], ['未暂存', data.unstaged_patch]].forEach(function (section) {
        if (!section[1]) return;
        const heading = document.createElement('h3');
        heading.textContent = section[0];
        docEl.appendChild(heading);
        docEl.appendChild(patchView(section[1]));
      });
      if (data.truncated) notice(docEl, 'patch 已截断');
    } catch (err) {
      showError('diff 加载失败', err.message);
    }
  }

  function renderMermaid(root) {
    const nodes = Array.from(root.querySelectorAll('pre > code.language-mermaid')).map(function (code) {
      const pre = document.createElement('pre');
      pre.className = 'mermaid';
      pre.textContent = code.textContent;
      code.parentElement.replaceWith(pre);
      return pre;
    });
    if (!nodes.length) return Promise.resolve();
    return mermaid.run({ nodes: nodes, suppressErrors: true }).catch(function () {}).then(function () {
      nodes.forEach(function (node) {
        if (node.querySelector('svg[aria-roledescription="error"]')) {
          const pre = document.createElement('pre');
          pre.className = 'mermaid-error';
          pre.textContent = node.textContent.trim();
          node.replaceWith(pre);
        }
      });
    });
  }

  async function showFile(path) {
    try {
      const data = await api('/api/file', { path: path });
      selectedFile = path;
      setUrl(currentPath, path);
      docEl.replaceChildren();
      notice(docEl, path + ' · ' + formatBytes(data.size) + (data.truncated ? ' · 已截断' : ''));
      if (data.binary) { notice(docEl, '二进制文件，不预览'); return; }
      if (/\.(md|markdown)$/i.test(path)) {
        const body = document.createElement('div');
        body.innerHTML = DOMPurify.sanitize(marked.parse(data.content));
        docEl.appendChild(body);
        await renderMermaid(body);
      } else {
        const pre = document.createElement('pre');
        pre.textContent = data.content;
        docEl.appendChild(pre);
      }
    } catch (err) {
      showError('文件加载失败', err.message);
    }
  }

  document.getElementById('new-tab').addEventListener('click', function () {
    const target = '/view?focus=1&path=' + encodePath(currentPath);
    const filePart = selectedFile ? '&file=' + encodePath(selectedFile) : '';
    window.open(target + filePart + (gitOnly ? '' : '&git=0'), '_blank');
  });

  selectDir(DEFAULT_PATH);
  if (params.get('file')) showFile(params.get('file'));
})();
