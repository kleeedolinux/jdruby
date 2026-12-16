# compat7: Dir.[] / Dir.glob keywords, "." matched by explicit dot patterns, errors.
require "tmpdir"
Dir.mktmpdir do |d|
  Dir.chdir(d) do
    Dir.mkdir(".dsub"); Dir.mkdir("sub")
    File.write(".dfile", ""); File.write("a", ""); File.write(".dsub/.x", ""); File.write("sub/b", "")
    p Dir[".*"].sort, Dir.glob(".**").sort, Dir.glob("**/"), Dir.glob("*/.*"), Dir.glob("{.,sub}/")
    p Dir.glob("sub/.*"), Dir.glob(".dsub/.*").sort, Dir.glob("**/.*").sort, Dir.glob(".*/").sort
    p Dir.glob("*", File::FNM_DOTMATCH).sort, Dir.glob(".*", base: "sub"), Dir.glob("{.*,a}").sort
    p Dir["*", sort: false].sort, Dir["*", "sub/*", sort: true], Dir["*", base: "sub"]
    [-> { Dir["a\0b"] }, -> { Dir.glob("a\0b") }, -> { Dir.glob("*", sort: 1) }, -> { Dir["*", sort: nil] },
     -> { Dir["あ".encode("UTF-16LE")] }].each do |f|
      f.call
      p :no_error
    rescue => e
      p [e.class, e.message]
    end
  end
end
