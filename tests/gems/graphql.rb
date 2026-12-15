# graphql: a tiny schema with an object type, arguments, a list, a mutation, errors
require "graphql"
class BookType < GraphQL::Schema::Object
  field :title, String, null: false
  field :pages, Integer
end
BOOKS = [{ title: "A", pages: 10 }, { title: "B", pages: 20 }]
class QueryType < GraphQL::Schema::Object
  field :books, [BookType], null: false do
    argument :min_pages, Integer, required: false
  end
  def books(min_pages: 0) = BOOKS.select { _1[:pages] >= min_pages }
end
class AddBook < GraphQL::Schema::Mutation
  argument :title, String
  field :count, Integer
  def resolve(title:) = (BOOKS << { title: title, pages: 1 }; { count: BOOKS.size })
end
class MutationType < GraphQL::Schema::Object
  field :add_book, mutation: AddBook
end
class S < GraphQL::Schema
  query QueryType
  mutation MutationType
end
p S.execute("{ books(minPages: 15) { title pages } }").to_h
p S.execute('mutation { addBook(title: "C") { count } }').to_h
p S.execute("{ nope }").to_h["errors"].first["message"]
p S.to_definition.include?("type BookType")
