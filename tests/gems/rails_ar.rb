# ActiveRecord + sqlite3: connection, migrations, CRUD, queries, validations, callbacks,
# associations, transactions, a second (file) database. Prints each step like
# tests/gems/rails.rb; prerequisite steps (step!) stop the run, the others continue.
require "tmpdir"
$stdout.sync = true
$fails = 0
def step(n, fatal: false)
  r = yield
  puts "ok #{n}"
  r
rescue Exception => e
  $fails += 1
  puts "FAIL #{n}: #{e.class}: #{e.message.lines.first&.chomp}"
  puts e.backtrace.to_a.first(8).map { "  " + _1.sub(%r{^.*/gems/}, "gems/") }
  exit 1 if fatal
  nil
end
def step!(n, &b) = step(n, fatal: true, &b)
step!("require active_record") { require "active_record" }
step!("connect sqlite3 memory") do
  ActiveRecord::Base.establish_connection(adapter: "sqlite3", database: ":memory:")
  ActiveRecord::Base.connection.execute("select 1")
end
step!("migration") do
  ActiveRecord::Migration.verbose = false
  ActiveRecord::Schema.define do
    create_table :posts do |t|
      t.string :title, null: false
      t.integer :views, default: 0
      t.timestamps
    end
    create_table :comments do |t|
      t.references :post
      t.string :body
    end
  end
end
step!("migration class + add_column") do
  Class.new(ActiveRecord::Migration[8.1]) do
    def change = add_column(:posts, :state, :string, default: "draft")
  end.migrate(:up)
  p ActiveRecord::Base.connection.columns(:posts).map(&:name)
end
$log = []
class Post < ActiveRecord::Base
  has_many :comments, dependent: :destroy
  validates :title, presence: true, length: { maximum: 10 }
  before_save { self.title = title.strip }
  after_create { $log << [:created, id] }
  # AR_NO_SCOPE=1: diagnostic only (Module subclass blocker, repro/module_subclass.rb)
  scope :popular, -> { where("views > ?", 1) } unless ENV["AR_NO_SCOPE"]
end
class Comment < ActiveRecord::Base
  belongs_to :post
  validates :body, presence: true
end
step("create") { Post.create!(title: " hello ", views: 3); Post.create!(title: "world"); p $log }
step("find") { p Post.find(1).title, Post.find_by(title: "world").id }
step("where/count") { p Post.where("views > ?", 1).pluck(:title), Post.where(views: 0).count, (ENV["AR_NO_SCOPE"] ? :skipped : Post.popular.count) }
step("order/limit/offset") { p Post.order(views: :desc).limit(1).pluck(:title), Post.order(:id).offset(1).first.title }
step("validation") do
  q = Post.new(title: "x" * 11)
  p q.valid?, q.errors.full_messages, Post.new.tap(&:valid?).errors.full_messages
end
step("associations has_many/belongs_to") do
  pst = Post.find(1)
  pst.comments.create!(body: "c1")
  pst.comments.create!(body: "c2")
  p pst.comments.count, Comment.first.post.title, Comment.new(post: pst).valid?
end
step("joins/includes") do
  p Post.joins(:comments).distinct.pluck(:title)
  p Post.includes(:comments).order(:id).map { [_1.title, _1.comments.size] }
  p Post.left_joins(:comments).group(:title).count
end
step("transaction + rollback") do
  Post.transaction do
    Post.create!(title: "tx")
    raise ActiveRecord::Rollback
  end
  p Post.where(title: "tx").exists?
  begin
    Post.transaction { Post.create!(title: "ok1"); Post.create!(title: nil) }
  rescue ActiveRecord::RecordInvalid => e
    p e.class
  end
  p Post.where(title: "ok1").exists?
end
step("update/destroy") do
  Post.find(2).update!(views: 9)
  Post.find(1).destroy
  p Post.order(:id).pluck(:id, :views), Comment.count
end
step("update_all/aggregate") { Post.update_all(views: 5); p Post.sum(:views), Post.maximum(:id), Post.average(:views).to_f }
step("second connection (file db)") do
  dir = Dir.mktmpdir
  klass = Class.new(ActiveRecord::Base) { self.abstract_class = true }
  Object.const_set(:OtherBase, klass)
  OtherBase.establish_connection(adapter: "sqlite3", database: "#{dir}/other.sqlite3")
  OtherBase.connection.create_table(:notes) { |t| t.string :text }
  Object.const_set(:Note, Class.new(OtherBase))
  Note.create!(text: "n")
  p Note.count, Post.count, Note.connection.equal?(Post.connection)
end
puts "fails: #{$fails}"
