# aws-sdk-core: load, SigV4 signer on a fixed request/time (deterministic), credentials, JSON/XML builders
require "aws-sdk-core"
require "aws-sigv4"
s = Aws::Sigv4::Signer.new(service: "s3", region: "us-east-1",
                           access_key_id: "AKIDEXAMPLE", secret_access_key: "wJalrXUtnFEMI/K7MDENG+bPxRfiCYEXAMPLEKEY")
sig = s.sign_request(http_method: "GET", url: "https://examplebucket.s3.amazonaws.com/test.txt",
                     headers: { "X-Amz-Date" => "20130524T000000Z" }, body: "")
p sig.headers["authorization"]
p sig.headers["x-amz-content-sha256"]
c = Aws::Credentials.new("a", "b")
p c.set?, Aws::Partitions.partition("aws").region("us-west-2").name
p Aws::Json.dump({ "a" => [1, 2] }), Aws::Json.load('{"x":true}')
