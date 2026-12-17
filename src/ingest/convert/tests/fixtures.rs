//! Small realistic inputs with their whole expected markdown.

use super::*;

const NEWS_PAGE: &str = r#"<!DOCTYPE html>
<html lang="en"><head>
  <meta charset="utf-8"><title>Rates rise again | Example News</title>
  <link rel="stylesheet" href="/s.css"><script>window.dataLayer = [];</script>
  <style>body { font: 16px serif }</style>
</head>
<body>
  <nav class="top"><ul><li><a href="/">Home</a></li><li><a href="/world">World</a></li></ul></nav>
  <main>
    <article>
      <h1>Rates rise   again</h1>
      <p class="byline">By <a href="/authors/jane">Jane Doe</a> &middot; 15 Dec 2026</p>
      <figure><img src="/img/chart.png" alt="Rate chart"><figcaption>The rate since 2020.</figcaption></figure>
      <p>The central bank raised its key rate to <strong>4.5&nbsp;%</strong>, citing
         <em>persistent</em> inflation.</p>
      <h2>What changes</h2>
      <ul>
        <li>Mortgages: +0.25&nbsp;pp</li>
        <li>Savings: see <a href="https://bank.example/rates?a=1&amp;b=2">the table</a></li>
      </ul>
      <blockquote><p>We will do what it takes.</p></blockquote>
      <p>Share: <button onclick="share()">Share</button> <a href="javascript:share()">link</a></p>
    </article>
  </main>
  <footer><p>&copy; 2026 Example News &mdash; <a href="/privacy">Privacy</a></p></footer>
  <script>track()</script>
</body></html>"#;

/// Whitespace (`&nbsp;` too) collapses to one space.
const NEWS_MD: &str = "- [Home](https://news.example/)
- [World](https://news.example/world)

# Rates rise again

By [Jane Doe](https://news.example/authors/jane) · 15 Dec 2026

![Rate chart](https://news.example/img/chart.png)

The rate since 2020.

The central bank raised its key rate to **4.5 %**, citing *persistent* inflation.

## What changes

- Mortgages: +0.25 pp
- Savings: see [the table](https://bank.example/rates?a=1&b=2)

> We will do what it takes.

Share: link

© 2026 Example News — [Privacy](https://news.example/privacy)";

/// A WordPress `content:encoded` (the feed's XML already decoded).
const WORDPRESS: &str = r#"<p>First paragraph with a <a href="https://blog.example/2026/12/post/">link</a>.</p>
<p><img decoding="async" width="300" src="https://blog.example/wp-content/uploads/x-300x200.jpg" alt="" srcset="a 300w, b 1024w" /></p>
<h3 class="wp-block-heading">Code</h3>
<pre class="wp-block-code"><code>let x = a &lt; b &amp;&amp; c;
println!("{x}");</code></pre>
<ol class="wp-block-list"><li>One</li><li>Two <code>`tick`</code></li></ol>
<p>The post <a href="https://blog.example/p/">Title</a> appeared first on <a href="https://blog.example">Blog</a>.</p>"#;

const WORDPRESS_MD: &str = "First paragraph with a [link](https://blog.example/2026/12/post/).

![](https://blog.example/wp-content/uploads/x-300x200.jpg)

### Code

```
let x = a < b && c;
println!(\"{x}\");
```

1. One
2. Two `` `tick` ``

The post [Title](https://blog.example/p/) appeared first on [Blog](https://blog.example/).";

/// An Atom `<content type="html">` (decoded), relative links.
const ATOM: &str = r#"<div><p>Release <b>1.2</b> is out &#8212; see the <a href="notes.html">notes</a>.</p>
<table><thead><tr><th>Version</th><th>Date</th></tr></thead>
<tbody><tr><td>1.2</td><td>2026-12-01</td></tr><tr><td>1.1</td><td>2026-06-01</td></tr></tbody></table>
<p>Questions? <a href="mailto:dev@proj.example">Mail us</a>.</p></div>"#;

const ATOM_MD: &str = "Release **1.2** is out — see the [notes](https://news.example/a/notes.html).

Version | Date\\
1\\.2 | 2026-12-01\\
1\\.1 | 2026-06-01

Questions? [Mail us](mailto:dev@proj.example).";

#[test]
fn news_page() {
    assert_eq!(md(NEWS_PAGE), NEWS_MD);
}

#[test]
fn wordpress_content() {
    assert_eq!(md(WORDPRESS), WORDPRESS_MD);
}

#[test]
fn atom_content() {
    assert_eq!(md(ATOM), ATOM_MD);
}
