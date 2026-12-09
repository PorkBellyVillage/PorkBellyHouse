// Summary may contain inline counts. Page-specific controls mount in .page-actions.
export function pageHeader(title, summary) {
  return `<header class="page-head"><h1 tabindex="-1">${title}</h1><p>${summary}</p><div class="page-actions"></div></header>`;
}
