# sequel on sqlite3 (in-memory): schema, datasets, models, transactions
require "sequel"
DB = Sequel.sqlite
DB.create_table(:posts) { primary_key :id; String :title, null: false; Integer :votes, default: 0 }
DB.create_table(:comments) { primary_key :id; foreign_key :post_id, :posts; String :body }
class Post < Sequel::Model; one_to_many :comments; end
class Comment < Sequel::Model; many_to_one :post; end
a = Post.create(title: "first", votes: 3)
b = Post.create(title: "second")
a.add_comment(body: "nice")
a.add_comment(body: "ok")
p Post.count, Post.order(:title).map(:title), Post.where { votes > 1 }.select_map(:title)
p a.comments.map(&:body), Comment.first.post.title
p DB[:posts].where(id: b.id).update(votes: 7), DB[:posts].sum(:votes), DB[:posts].group_and_count(:votes).order(:votes).all
DB.transaction(rollback: :always) { Post.create(title: "gone") }
p Post.count
p DB[:posts].where(Sequel.like(:title, "f%")).sql
begin
  Post.create(title: nil)
rescue Sequel::Error => e
  p e.class.ancestors.include?(Sequel::Error)
end
