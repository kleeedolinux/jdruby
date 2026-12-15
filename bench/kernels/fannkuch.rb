def fannkuch(n)
  p = (0..n).to_a
  s = (0..n).to_a
  q = (0..n).to_a
  sign = 1
  sum = maxflips = 0
  while true
    q0 = p[1]
    if q0 != 1
      q = p.dup
      flips = 1
      until (qq = q[q0]) == 1
        q[q0] = q0
        if q0 >= 4
          i, j = 2, q0 - 1
          while i < j
            q[i], q[j] = q[j], q[i]
            i += 1
            j -= 1
          end
        end
        q0 = qq
        flips += 1
      end
      sum += sign * flips
      maxflips = flips if flips > maxflips
    end
    if sign == 1
      p[1], p[2] = p[2], p[1]
      sign = -1
    else
      p[2], p[3] = p[3], p[2]
      sign = 1
      i = 3
      while i <= n && s[i] == 1
        return [sum, maxflips] if i == n
        s[i] = i
        t = p.delete_at(1)
        i += 1
        p.insert(i, t)
      end
      s[i] -= 1 if i <= n
    end
  end
end
sum, flips = fannkuch(10)
puts "#{sum}\nPfannkuchen(10) = #{flips}"
