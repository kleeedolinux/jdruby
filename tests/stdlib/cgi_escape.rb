require "cgi"
p CGI.escape("a b&c/é"), CGI.unescape("a+b%26c"), CGI.escapeHTML("<x>&'\""), CGI.unescapeHTML("&lt;&amp;&#39;&quot;&gt;")
p CGI.escapeURIComponent("a b") rescue p $!.class
