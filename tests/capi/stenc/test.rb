require "stenc"

def t(label)
  r = yield
  puts "#{label}: #{r.inspect}"
rescue Exception => e
  puts "#{label}: raised #{e.class}: #{e.message}"
end

t("st") { CapiStEnc.st }
t("enc ascii") { CapiStEnc.enc("hello") }
t("enc utf8") { CapiStEnc.enc("héllo wörld") }
t("enc binary") { CapiStEnc.enc("ab\xff".b) }
t("enc_check ok") { CapiStEnc.enc_check("a", "b".b) }
t("enc_check fail") { CapiStEnc.enc_check("é", "\xff".b) }
t("nogvl") { CapiStEnc.nogvl(1000) }
t("mutex") { CapiStEnc.mutex }
t("util") { CapiStEnc.util }
t("thread_local") { [CapiStEnc.thread_local, Thread.current[:capi_tl]] }
