// The dashboard's own line icons, drawn on a 24-unit field with one stroke width. icon("home") is an <svg> that takes the text colour.
const D = {
  home: "M4 11 12 4l8 7v8.5h-5.5V14h-5v5.5H4Z",
  library: "M4 5h5v14H4zM9 5h4v14H9zM14.5 6l3.8-1 3.5 13.2-3.9 1Z",
  calendar: "M4 6h16v14H4zM4 10.5h16M8.5 3.5V8M15.5 3.5V8",
  queue: "M12 4v10.5M7.5 10.5 12 15l4.5-4.5M4.5 19.5h15",
  requests: "M12 5v14M5 12h14",
  history: "M4.5 12a7.5 7.5 0 1 0 2.6-5.7L4.5 8.5M4.5 4v4.5H9M12 8v4.5l3 1.8",
  manage: "M4 8h9M18 8h2M4 16h2M11 16h9M15.5 5.5v5M8.5 13.5v5",
  search: "M10.5 4.5a6 6 0 1 1 0 12 6 6 0 0 1 0-12ZM15 15l4.5 4.5",
  indexers: "M12 12h.01M8.8 15.2a4.5 4.5 0 0 1 0-6.4M15.2 8.8a4.5 4.5 0 0 1 0 6.4M6 18a8.5 8.5 0 0 1 0-12M18 6a8.5 8.5 0 0 1 0 12",
  profiles: "M12 4l2.3 4.9 5.2.7-3.8 3.7.9 5.3-4.6-2.5-4.6 2.5.9-5.3L4.5 9.6l5.2-.7Z",
  storage: "M4 5h16v5.5H4zM4 13.5h16V19H4zM7.5 7.8h.01M7.5 16.3h.01",
  gateway: "M12 4v5M12 15v5M4 12h5M15 12h5M12 9a3 3 0 1 1 0 6 3 3 0 0 1 0-6Z",
  servers: "M5 4h14v12H5zM9 20h6M12 16v4",
  users: "M9 4.5a3.5 3.5 0 1 1 0 7 3.5 3.5 0 0 1 0-7ZM3 19.5c0-3.3 2.7-5.5 6-5.5s6 2.2 6 5.5M16 5a3.2 3.2 0 0 1 0 6M17.5 14.3c2.1.7 3.5 2.6 3.5 5.2",
  roles: "M12 3.5 19 6v5.5c0 4.3-2.9 7.5-7 9-4.1-1.5-7-4.7-7-9V6ZM9 12l2.2 2.2L15.2 10",
  devices: "M3.5 5h13v9h-13zM7 18h6M18 9h3v10h-5v-2",
  activity: "M3.5 12.5H8L10.5 6l3.5 12 2.5-5.5h4",
  settings: "M12 9a3 3 0 1 1 0 6 3 3 0 0 1 0-6ZM12 3.5V6M12 18v2.5M3.5 12H6M18 12h2.5M6 6l1.8 1.8M16.2 16.2 18 18M18 6l-1.8 1.8M7.8 16.2 6 18",
  tasks: "M12 4a8 8 0 1 1 0 16 8 8 0 0 1 0-16ZM12 7.5V12l3 2",
  backup: "M4 7.5h16v12H4zM6 4.5h12M12 10.5v6M9.5 14l2.5 2.5 2.5-2.5",
  logs: "M5 6h14M5 10.5h9M5 15h14M5 19.5h6",
  notifications: "M6 16.5V11a6 6 0 0 1 12 0v5.5l1.5 1h-15ZM10 20h4",
  info: "M12 4a8 8 0 1 1 0 16 8 8 0 0 1 0-16ZM12 11v5M12 8h.01",
  profile: "M12 4.5a3.7 3.7 0 1 1 0 7.4 3.7 3.7 0 0 1 0-7.4ZM5 19.5c0-3.5 3.1-5.6 7-5.6s7 2.1 7 5.6",
  apikeys: "M8 11.5a4 4 0 1 1 0 8 4 4 0 0 1 0-8ZM11 12.7 19.5 4M15.5 8l3 3",
  signout: "M10 4.5H5v15h5M14 8l4 4-4 4M18 12H9",
  more: "M6 12h.01M12 12h.01M18 12h.01",
  left: "M14.5 5.5 8 12l6.5 6.5",
  right: "M9.5 5.5 16 12l-6.5 6.5",
  check: "M5 12.5l4.5 4.5L19 7.5",
  grid: "M4.5 4.5h6v6h-6zM13.5 4.5h6v6h-6zM4.5 13.5h6v6h-6zM13.5 13.5h6v6h-6z",
  list: "M9 6.5h11M9 12h11M9 17.5h11M4.5 6.5h.01M4.5 12h.01M4.5 17.5h.01",
  star: "M12 4l2.3 4.9 5.2.7-3.8 3.7.9 5.3-4.6-2.5-4.6 2.5.9-5.3L4.5 9.6l5.2-.7Z",
};
const NS = "http://www.w3.org/2000/svg";
export function icon(name, cls = "") {
  const s = document.createElementNS(NS, "svg");
  for (const [k, v] of [["viewBox", "0 0 24 24"], ["class", `icon icon-${name} ${cls}`.trim()], ["aria-hidden", "true"], ["focusable", "false"]]) s.setAttribute(k, v);
  const p = document.createElementNS(NS, "path");
  p.setAttribute("d", D[name] || D.more);
  s.append(p);
  return s;
}
