// Desktop fills a plugin SVG with one color, so the eyes are cut out of the
// face instead of drawn over it. colony/set-picture.sh replaces this file.
export const FACE =
  '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 36">' +
  '<mask id="eyes"><rect width="40" height="36" fill="#fff"/><circle cx="14" cy="22" r="2"/><circle cx="26" cy="22" r="2"/></mask>' +
  '<g mask="url(#eyes)">' +
  '<path d="M3 24c0-10 8-17 17-17s17 7 17 17c0 7-6 10-17 10S3 31 3 24z" fill="#fffafc" stroke="#e7c9da" stroke-width="1.6"/>' +
  '<ellipse cx="10" cy="26" rx="3" ry="1.8" fill="#f5a9cc"/><ellipse cx="30" cy="26" rx="3" ry="1.8" fill="#f5a9cc"/>' +
  '<circle cx="20" cy="7" r="5" fill="#f29233"/><path d="M20 3c1-3 5-4 7-3-2 2-5 3-7 3z" fill="#5fae6e"/>' +
  "</g></svg>";
