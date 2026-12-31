import assert from "node:assert/strict";
import { parseLinks, isVideoLink, isYouTubeLink, isBiliSeason, linkKey } from "../src/links.ts";

const season = 'https://space.bilibili.com/10000001/lists/20000002?type=season';
const series = season.replace('type=season', 'type=series');
const oldSeries = 'https://space.bilibili.com/1/channel/seriesdetail?sid=42';
assert.ok(isBiliSeason(season));
assert.ok(isBiliSeason(season.replace('?type=season', '/?from=share')));
assert.ok(isBiliSeason('https://space.bilibili.com/1/channel/collectiondetail?sid=42'));
for (const url of [series, series.replace('?type=', '/?from=share&type=') + '#top',
  oldSeries, oldSeries + '&type=series']) {
  assert.ok(isBiliSeason(url), url);
  assert.deepEqual(parseLinks('【分享】 ' + url + '。').valid, [url]);
  assert.deepEqual(parseLinks('[' + url + '](' + url + ')').valid, [url]);
  assert.equal(linkKey(url), url);
}
const batch = parseLinks('https://www.bilibili.com/video/BV1Demo00001\n' + series + '\n' + series);
assert.equal(batch.valid.find(isBiliSeason), series);
assert.equal(batch.duplicates, 1);
assert.deepEqual(parseLinks(season + '\n' + series).valid, [season, series]);
assert.deepEqual(parseLinks('\\\n' + season.replace(':','\\:') + ' \\').valid, [season]);
assert.deepEqual(parseLinks(season + '\\').valid, [season]);
for (const other of [season.replace('season','unknown'), season + '&type=series',
  series.replace('series',''), series + '&type=series', series + '&type=',
  series.replace('.com/', '.com:9876/'), series.replace('10000001','0'),
  oldSeries + '&sid=43', oldSeries + '&type=season', oldSeries.replace('42','0'),
  oldSeries.replace('seriesdetail', 'collectiondetail') + '&type=series',
  season.replace('.com/', '.com.invalid/'),season.replace('space.', 'user@space.'),
  season.replace('20000002','0'), 'https://www.bilibili.com/video/BV1Demo00001?p=1']) {
  assert.equal(isBiliSeason(other),false,other);
}

for (const value of ["", "ftp://invalid", "no link", "javascript:alert(1)", "http://", "https://a/ b"]) {
  assert.equal(isVideoLink(value), false, value);
}
const youtube = "https://youtu.be/abc?t=13";
const bilibili = "https://www.bilibili.com/video/BVexample/?p=2&key=ab%2B%2F%3D";
assert.deepEqual(parseLinks("【视频标题】 " + youtube + "。"), {
  valid: [youtube], invalid: [], duplicates: 0,
});
assert.deepEqual(parseLinks("\uFEFF" + youtube + "\r\n" + bilibili + " " + youtube + "\ninvalid\n"), {
  valid: [youtube, bilibili], invalid: ["invalid"], duplicates: 1,
});
assert.deepEqual(parseLinks("https://example.org/a_(b)\nhttps://example.org/a#c").valid,
  ["https://example.org/a_(b)", "https://example.org/a#c"]);
assert.equal(parseLinks(Array.from({length: 1000}, (_, i) => "https://example.org/" + i).join("\n")).valid.length, 1000);

for (const url of ["https://youtube.com/", "http://YOUTU.BE/abc", "https://m.youtube.com/shorts/abc",
  "https://www.youtube.com/watch?v=abc", "https://sub.music.youtube.com/"]) {
  assert.equal(isYouTubeLink(url), true, url);
}
for (const url of ["https://notyoutube.com/", "https://youtube.com.example.org/", "https://youtu.be.evil.test/",
  "https://youtube.com@other.test/", "https://example.org/?next=youtube.com", "ftp://youtube.com/",
  "https://www.youtu.be/abc", "https://youtube.com:bad/", "youtu.be/abc", ""]) {
  assert.equal(isYouTubeLink(url), false, url);
}

const watch = "https://www.youtube.com/watch?v=abc_D-1";
const first = watch + "&pp=xyz&feature=share&si=abc";
const signed = "&t=35&list=items&sig=Ab%2b%2F%3d~%20x+y&key=1&key=2#clip?si=keep";
assert.equal(linkKey(first + signed), watch + signed);
assert.equal(linkKey("https://www.youtube.com/watch?pp=abc&v=abc_D-1&si=1"), watch);
assert.equal(linkKey("https://youtu.be/abc?si=1&pp=z#t=10"), "https://youtu.be/abc#t=10");
assert.equal(linkKey("https://m.youtube.com/shorts/abc?feature=share&pp=z&t=1"), "https://m.youtube.com/shorts/abc?t=1");
assert.deepEqual(parseLinks([first, watch, watch + "&si=123", watch + "&t=1", watch + "&t=2",
  youtube + "&si=abc", youtube].join("\n")), {
  valid: [first, watch + "&t=1", watch + "&t=2", youtube + "&si=abc"], invalid: [], duplicates: 3,
});
for (const url of [bilibili, "https://youtube.com.example.org/watch?v=abc", "https://youtu.be/",
  "https://youtu.be/abc/other", "https://youtube.com/watch", "https://youtube.com/watch?v=",
  "https://youtube.com/watch?v=one&v=two", "https://youtube.com/shorts/", "https://youtube.com/live/abc",
  "https://youtube.com/playlist?list=abc", "https://youtube.com/embed/abc"]) {
  const raw = url + (url.includes("?") ? "&" : "?") + "si=x&pp=y&feature=share";
  assert.equal(linkKey(raw), raw);
}
assert.equal(linkKey(watch + "&signed=si=1&ppx=1&feature_id=2#t=0"), watch + "&signed=si=1&ppx=1&feature_id=2#t=0");
console.log("Link extraction, validation, queries and deduplication passed");
